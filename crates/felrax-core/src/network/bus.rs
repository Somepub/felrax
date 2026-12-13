//! Bounded inbound/transport queues, publication policies, and delivery status tracking.
//! Replaceable state uses coalescing and retention keys; distinct events remain
//! separate publications. Queue acceptance and transport acknowledgements are not
//! confirmations that every remote member has applied an application command.

mod inbound;
mod transport;

use crate::{
    felrax_discovery::{DiscoveryPacket, discovery_packet},
    felrax_message::{Envelope, ReplayStatus},
    group::{self, GroupId},
    network::monitor::{NetworkIngressSource, NetworkMonitor},
    time::now_ts,
};
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use parking_lot::{Mutex, RwLock};
use prost::Message;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, atomic::AtomicBool},
};

#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::AtomicUsize;

const INBOUND_CAPACITY: usize = 4_096;
const CONTROL_INBOUND_CAPACITY: usize = 512;
const TRANSPORT_CAPACITY: usize = 4_096;
const OUTBOX_CAPACITY: usize = 4_096;
const INBOUND_DEDUP_CAPACITY: usize = 65_536;
#[cfg(not(target_arch = "wasm32"))]
const HISTORY_QUEUE_WAIT: std::time::Duration = std::time::Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportStatus {
    pub active_transports: usize,
    pub pending_envelopes: usize,
}

#[derive(Debug, Clone)]
pub struct InboundEnvelope {
    pub envelope: Envelope,
    pub source: NetworkIngressSource,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ServerReplayDiagnostics {
    pub scanned: u64,
    pub total: u64,
    pub server_total: u64,
    pub cursor: u64,
    pub cached_delivered: u64,
    pub replay_delivered: u64,
    pub filtered: u64,
    pub decrypt_failed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerConnectionState {
    Connecting,
    Connected,
    Reconnecting,
    Disconnected,
}

#[derive(Debug, Clone, Default)]
pub struct RouteHistoryStatus {
    pub requested: bool,
    pub active: bool,
    pub completed: bool,
    pub failed: bool,
    pub attempts: u32,
    pub scanned: u64,
    pub total: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishDisposition {
    Delivered { transports: usize },
    Queued,
    Coalesced,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublishUpdateKind {
    Queued,
    Retried { attempt: u32 },
    Dispatched { transports: usize },
    Failed { reason: String },
    Expired { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishUpdate {
    pub operation_id: String,
    pub object_id: String,
    pub group_id: GroupId,
    pub kind: PublishUpdateKind,
}

#[derive(Debug, Clone)]
pub struct PublishObserver {
    operation_id: String,
    object_id: String,
    updates: Sender<PublishUpdate>,
}

impl PublishObserver {
    pub fn new(
        operation_id: impl Into<String>,
        object_id: impl Into<String>,
        updates: Sender<PublishUpdate>,
    ) -> Self {
        Self {
            operation_id: operation_id.into(),
            object_id: object_id.into(),
            updates,
        }
    }

    pub fn update(&self, group_id: GroupId, kind: PublishUpdateKind) {
        let _ = self.updates.send(PublishUpdate {
            operation_id: self.operation_id.clone(),
            object_id: self.object_id.clone(),
            group_id,
            kind,
        });
    }
}

#[derive(Clone)]
pub struct NetworkBus {
    inner: Arc<Inner>,
}

struct Inner {
    tx_control_inbound: Sender<InboundEnvelope>,
    rx_control_inbound: Receiver<InboundEnvelope>,
    tx_live_inbound: Sender<InboundEnvelope>,
    rx_live_inbound: Receiver<InboundEnvelope>,
    tx_inbound: Sender<InboundEnvelope>,
    rx_inbound: Receiver<InboundEnvelope>,
    transports: Mutex<TransportState>,
    on_wake: RwLock<Option<Box<dyn Fn() + Send + Sync>>>,
    replay_status: RwLock<ReplayStatus>,
    route_history_requested: AtomicBool,
    chat_history_requested: AtomicBool,
    #[cfg(not(target_arch = "wasm32"))]
    server_history_reset_generation: AtomicUsize,
    #[cfg(not(target_arch = "wasm32"))]
    route_history_workers: AtomicUsize,
    route_history_status: RwLock<RouteHistoryStatus>,
    monitor: NetworkMonitor,
    inbound_ids: Mutex<InboundIds>,
    server_replay: Mutex<HashMap<String, ServerReplayDiagnostics>>,
    server_connections: Mutex<HashMap<String, ServerConnectionState>>,
    server_envelopes: Mutex<HashMap<Vec<u8>, String>>,
    pending_server_checkpoints: Mutex<HashMap<String, Vec<u8>>>,
}

#[derive(Default)]
struct InboundIds {
    values: std::collections::HashSet<Vec<u8>>,
    order: VecDeque<Vec<u8>>,
}

#[derive(Default)]
struct TransportState {
    active: HashMap<u64, TransportSink>,
    outbox: VecDeque<QueuedEnvelope>,
}

#[derive(Clone)]
struct TransportSink {
    envelopes: Sender<Vec<u8>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl TransportSink {
    fn try_send(&self, bytes: Vec<u8>) -> Result<(), TrySendError<Vec<u8>>> {
        self.envelopes.try_send(bytes)?;
        if let Some(wake) = &self.wake {
            wake();
        }
        Ok(())
    }
}

struct QueuedEnvelope {
    bytes: Vec<u8>,
    snapshot_key: Option<(Vec<u8>, Vec<u8>)>,
    expires_at: u64,
    attempts: u32,
    retry_at: u64,
    tracking: Option<(PublishObserver, GroupId)>,
}

#[derive(Debug, Clone)]
pub struct PublishPolicy {
    pub coalesce_key: Option<(Vec<u8>, Vec<u8>)>,
    pub persist_state: bool,
    pub retain_state_history: bool,
    pub expires_at: u64,
    pub state_tombstone: bool,
}

impl Default for PublishPolicy {
    fn default() -> Self {
        Self {
            coalesce_key: None,
            persist_state: true,
            retain_state_history: false,
            expires_at: 0,
            state_tombstone: false,
        }
    }
}

impl NetworkBus {
    pub fn new() -> Self {
        let (tx_control_inbound, rx_control_inbound) =
            bounded::<InboundEnvelope>(CONTROL_INBOUND_CAPACITY);
        let (tx_live_inbound, rx_live_inbound) = bounded::<InboundEnvelope>(INBOUND_CAPACITY);
        let (tx_inbound, rx_inbound) = bounded::<InboundEnvelope>(INBOUND_CAPACITY);
        Self {
            inner: Arc::new(Inner {
                tx_control_inbound,
                rx_control_inbound,
                tx_live_inbound,
                rx_live_inbound,
                tx_inbound,
                rx_inbound,
                transports: Mutex::new(TransportState::default()),
                on_wake: RwLock::new(None),
                replay_status: RwLock::new(ReplayStatus::default()),
                route_history_requested: AtomicBool::new(false),
                chat_history_requested: AtomicBool::new(false),
                #[cfg(not(target_arch = "wasm32"))]
                server_history_reset_generation: AtomicUsize::new(0),
                #[cfg(not(target_arch = "wasm32"))]
                route_history_workers: AtomicUsize::new(0),
                route_history_status: RwLock::new(RouteHistoryStatus::default()),
                monitor: NetworkMonitor::default(),
                inbound_ids: Mutex::new(InboundIds::default()),
                server_replay: Mutex::new(HashMap::new()),
                server_connections: Mutex::new(HashMap::new()),
                server_envelopes: Mutex::new(HashMap::new()),
                pending_server_checkpoints: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn set_wake_hook(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.inner.on_wake.write() = Some(Box::new(f));
    }

    fn wake(&self) {
        if let Some(cb) = self.inner.on_wake.read().as_ref() {
            cb();
        }
    }
}

impl Default for NetworkBus {
    fn default() -> Self {
        Self::new()
    }
}

fn receive_discovery_packet(bytes: &[u8]) -> anyhow::Result<()> {
    let packet = DiscoveryPacket::decode(bytes)?;

    if packet.version != 1 {
        anyhow::bail!("unsupported discovery packet version {}", packet.version);
    }

    match packet.body {
        Some(discovery_packet::Body::Announcement(device)) => {
            let device = group::discovery::device_from_announcement(device)
                .ok_or_else(|| anyhow::anyhow!("invalid device announcement"))?;

            let now = now_ts().seconds.max(0) as u64;
            if device.expires_at <= now || device.expires_at > now.saturating_add(900) {
                anyhow::bail!("invalid device announcement expiry");
            }

            let discovery_id = device.discovery_id.clone();
            let device_id = device.device_id.clone();
            group::discovery::announce(device);
            group::discovery::observe_remote_announcement(&discovery_id, &device_id);
        }

        Some(discovery_packet::Body::Invite(_)) => {}
        _ => {}
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Envelope, NetworkBus, NetworkIngressSource, PublishDisposition, PublishObserver,
        PublishPolicy, PublishUpdateKind, TRANSPORT_CAPACITY, TransportStatus,
    };
    use crate::{
        felrax_discovery::{DiscoveryPacket, GroupPresence, discovery_packet},
        felrax_message::{Ack, DiscoveryPayload, StaticGroupPayload, Version, envelope},
        group::{UNSET, encode_group_id},
        time::now_ts,
    };
    use prost::Message as _;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn group_message(uid: &str, marker: u8) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            transport_uid: uid.as_bytes().to_vec(),
            group_id: encode_group_id(42),
            body: Some(envelope::Body::StaticGroup(StaticGroupPayload {
                ciphertext: vec![marker],
                ..Default::default()
            })),
        }
    }

    fn discovery(uid: &str) -> Envelope {
        let packet = DiscoveryPacket {
            version: 1,
            body: Some(discovery_packet::Body::Presence(GroupPresence::default())),
        };
        Envelope {
            version: Version::Version1 as i32,
            transport_uid: uid.as_bytes().to_vec(),
            group_id: encode_group_id(UNSET),
            body: Some(envelope::Body::Discovery(DiscoveryPayload {
                packet: packet.encode_to_vec(),
            })),
        }
    }

    #[test]
    fn group_envelope_reaches_inbound_queue() {
        let bus = NetworkBus::new();
        let envelope = group_message("group-test", 3);
        let ack = Envelope::decode(
            bus.receive_bytes(&envelope.encode_to_vec(), NetworkIngressSource::Stream)
                .as_slice(),
        )
        .unwrap();
        assert!(matches!(
            ack.body,
            Some(envelope::Body::Ack(Ack { ok: true, .. }))
        ));
        assert_eq!(bus.try_recv_inbound().unwrap().envelope, envelope);
    }

    #[test]
    fn live_envelopes_are_dequeued_before_queued_history() {
        let bus = NetworkBus::new();
        let historical = group_message("historical", 1);
        let live = group_message("live", 2);
        bus.receive_bytes(&historical.encode_to_vec(), NetworkIngressSource::History);
        bus.receive_bytes(&live.encode_to_vec(), NetworkIngressSource::Stream);

        let next = bus.try_recv_inbound().unwrap();
        assert_eq!(next.source, NetworkIngressSource::Stream);
        assert_eq!(next.envelope, live);
        assert_eq!(bus.try_recv_inbound().unwrap().envelope, historical);
    }

    #[test]
    fn discovery_wakes_runtime_and_bypasses_normal_backlog() {
        let bus = NetworkBus::new();
        let wakes = Arc::new(AtomicUsize::new(0));
        let wake_counter = wakes.clone();
        bus.set_wake_hook(move || {
            wake_counter.fetch_add(1, Ordering::Relaxed);
        });

        let historical = group_message("history", 1);
        let control = discovery("discovery");
        bus.receive_bytes(&historical.encode_to_vec(), NetworkIngressSource::History);
        let wakes_before_discovery = wakes.load(Ordering::Relaxed);
        let ack = Envelope::decode(
            bus.receive_bytes(&control.encode_to_vec(), NetworkIngressSource::Control)
                .as_slice(),
        )
        .unwrap();

        assert!(matches!(
            ack.body,
            Some(envelope::Body::Ack(Ack { ok: true, .. }))
        ));
        assert_eq!(wakes.load(Ordering::Relaxed), wakes_before_discovery + 1);
        assert_eq!(bus.try_recv_inbound().unwrap().envelope, control);
        assert_eq!(bus.try_recv_inbound().unwrap().envelope, historical);
    }

    #[test]
    fn publish_waits_for_transport_and_drains_on_registration() {
        let bus = NetworkBus::new();
        assert_eq!(
            bus.send_envelope(group_message("one", 1)),
            PublishDisposition::Queued
        );
        assert_eq!(bus.transport_status().pending_envelopes, 1);
        let transport = bus.register_transport(7);
        assert!(transport.try_recv().is_ok());
        assert_eq!(
            bus.transport_status(),
            TransportStatus {
                active_transports: 1,
                pending_envelopes: 0
            }
        );
    }

    #[test]
    fn tracked_publish_transitions_from_queued_to_dispatched() {
        let bus = NetworkBus::new();
        let (updates_tx, updates_rx) = crossbeam_channel::unbounded();
        let observer = PublishObserver::new("operation-1", "object-1", updates_tx);
        assert_eq!(
            bus.send_envelope_tracked(group_message("one", 1), Some((observer, 42))),
            PublishDisposition::Queued
        );
        assert_eq!(
            updates_rx.try_recv().unwrap().kind,
            PublishUpdateKind::Queued
        );

        let transport = bus.register_transport(11);
        assert!(transport.try_recv().is_ok());
        assert_eq!(
            updates_rx.try_recv().unwrap().kind,
            PublishUpdateKind::Dispatched { transports: 1 }
        );
    }

    #[test]
    fn transient_updates_coalesce_and_expired_updates_are_rejected() {
        let bus = NetworkBus::new();
        let policy = PublishPolicy {
            coalesce_key: Some((encode_group_id(42), b"pli".to_vec())),
            persist_state: true,
            retain_state_history: false,
            expires_at: now_ts().seconds.max(0) as u64 + 60,
            state_tombstone: false,
        };
        assert_eq!(
            bus.send_envelope_with_policy(group_message("one", 1), None, policy.clone()),
            PublishDisposition::Queued
        );
        assert_eq!(
            bus.send_envelope_with_policy(group_message("two", 2), None, policy),
            PublishDisposition::Coalesced
        );
        assert_eq!(bus.transport_status().pending_envelopes, 1);

        let expired = PublishPolicy {
            coalesce_key: None,
            persist_state: true,
            retain_state_history: false,
            expires_at: 1,
            state_tombstone: false,
        };
        assert_eq!(
            bus.send_envelope_with_policy(group_message("old", 3), None, expired),
            PublishDisposition::Failed
        );
        assert_eq!(bus.transport_status().pending_envelopes, 1);
    }

    #[test]
    fn tracked_outbox_reports_expiry_and_retry_states() {
        let bus = NetworkBus::new();
        let (updates_tx, updates_rx) = crossbeam_channel::unbounded();
        let observer = PublishObserver::new("operation-2", "object-2", updates_tx);
        let expired = PublishPolicy {
            coalesce_key: None,
            persist_state: true,
            retain_state_history: false,
            expires_at: 1,
            state_tombstone: false,
        };
        assert_eq!(
            bus.send_envelope_with_policy(
                group_message("expired", 1),
                Some((observer, 42)),
                expired,
            ),
            PublishDisposition::Failed
        );
        assert_eq!(
            updates_rx
                .try_iter()
                .map(|update| update.kind)
                .collect::<Vec<_>>(),
            vec![PublishUpdateKind::Expired {
                reason: "queued envelope already expired".to_owned()
            }]
        );

        let (updates_tx, updates_rx) = crossbeam_channel::unbounded();
        let observer = PublishObserver::new("operation-3", "object-3", updates_tx);
        let transport = bus.register_transport(12);
        for marker in 0..TRANSPORT_CAPACITY {
            assert!(matches!(
                bus.send_envelope(group_message(&format!("fill-{marker}"), marker as u8)),
                PublishDisposition::Delivered { .. }
            ));
        }
        assert_eq!(
            bus.send_envelope_tracked(group_message("retry", 255), Some((observer, 42))),
            PublishDisposition::Queued
        );
        assert!(matches!(
            updates_rx.try_recv().unwrap().kind,
            PublishUpdateKind::Queued
        ));
        bus.flush_transport(12);
        assert!(matches!(
            updates_rx.try_recv().unwrap().kind,
            PublishUpdateKind::Retried { attempt: 1 }
        ));
        drop(transport);
    }
}
