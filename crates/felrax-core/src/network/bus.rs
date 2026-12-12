//! Bounded inbound/transport queues, publication policies, and delivery status tracking.
//! Replaceable state uses coalescing and retention keys; distinct events remain
//! separate publications. Queue acceptance and transport acknowledgements are not
//! confirmations that every remote member has applied an application command.

use crate::{
    diagnostics::short_binary_id,
    envelope::{EnvelopeError, random_message_id},
    felrax_discovery::{DiscoveryPacket, discovery_packet},
    felrax_message::{Ack, Envelope, ReplayStatus, Version, envelope},
    group::{self, GroupId, UNSET, encode_group_id},
    network::{
        NetworkError,
        monitor::{NetworkEventStatus, NetworkIngressSource, NetworkMonitor},
    },
    time::now_ts,
};
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use parking_lot::{Mutex, RwLock};
use prost::Message;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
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

    fn decode_envelope(&self, bytes: &[u8]) -> Result<Envelope, NetworkError> {
        Envelope::decode(bytes).map_err(|e| EnvelopeError::Decode(e.to_string()).into())
    }

    fn encode_envelope(&self, env: &Envelope) -> Result<Vec<u8>, NetworkError> {
        let mut out = Vec::with_capacity(env.encoded_len());
        env.encode(&mut out)
            .map_err(|e| EnvelopeError::Encode(e.to_string()))?;
        Ok(out)
    }

    fn encode_ack(&self, uid: &[u8], ok: bool) -> Vec<u8> {
        self.encode_envelope(&Envelope {
            version: Version::Version1 as i32,
            transport_uid: random_message_id(),
            group_id: encode_group_id(UNSET),
            body: Some(envelope::Body::Ack(Ack {
                uid: uid.to_vec(),
                ok,
            })),
        })
        .unwrap_or_default()
    }

    fn enqueue_history(
        sender: &Sender<InboundEnvelope>,
        inbound: InboundEnvelope,
    ) -> Result<(), &'static str> {
        #[cfg(target_arch = "wasm32")]
        {
            sender.try_send(inbound).map_err(|error| match error {
                TrySendError::Full(_) => "full",
                TrySendError::Disconnected(_) => "disconnected",
            })
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            sender
                .send_timeout(inbound, HISTORY_QUEUE_WAIT)
                .map_err(|error| match error {
                    crossbeam_channel::SendTimeoutError::Timeout(_) => "timeout",
                    crossbeam_channel::SendTimeoutError::Disconnected(_) => "disconnected",
                })
        }
    }

    fn queue_control_inbound(&self, env: Envelope, source: NetworkIngressSource) -> bool {
        let message_id = short_binary_id(&env.transport_uid);
        let transport_uid = env.transport_uid.clone();
        let inbound = InboundEnvelope {
            envelope: env,
            source,
        };
        let queued = if matches!(
            inbound.source,
            NetworkIngressSource::History
                | NetworkIngressSource::Snapshot
                | NetworkIngressSource::Archive
        ) {
            Self::enqueue_history(&self.inner.tx_control_inbound, inbound)
        } else {
            self.inner
                .tx_control_inbound
                .try_send(inbound)
                .map_err(|error| match error {
                    TrySendError::Full(_) => "full",
                    TrySendError::Disconnected(_) => "disconnected",
                })
        };
        match queued {
            Ok(()) => {
                self.wake();
                true
            }
            Err(error) => {
                self.inner
                    .monitor
                    .mark_discarded(&transport_uid, "control-queue-full");
                log::warn!(
                    "Unable to queue control message={} reason={}",
                    message_id,
                    error
                );
                self.forget_inbound_id(&transport_uid);
                false
            }
        }
    }

    pub fn receive_bytes(&self, bytes: &[u8], source: NetworkIngressSource) -> Vec<u8> {
        self.receive_bytes_from_server(None, bytes, source)
    }

    pub fn receive_server_bytes(
        &self,
        server_id: impl Into<String>,
        bytes: &[u8],
        source: NetworkIngressSource,
    ) -> Vec<u8> {
        self.receive_bytes_from_server(Some(server_id.into()), bytes, source)
    }

    fn receive_bytes_from_server(
        &self,
        server_id: Option<String>,
        bytes: &[u8],
        source: NetworkIngressSource,
    ) -> Vec<u8> {
        let env = match self.decode_envelope(bytes) {
            Ok(env) => env,
            Err(err) => {
                self.inner
                    .monitor
                    .record_invalid_inbound(bytes.len(), source);
                log::error!("Failed to decode envelope: {err}");
                return self.encode_ack(&[], false);
            }
        };

        if source.is_history()
            && let Some(server_id) = server_id
        {
            self.remember_server_envelope(&env.transport_uid, server_id);
        }

        if !source.is_route_history() {
            self.inner.monitor.record_inbound(&env, bytes.len(), source);
        }

        let inbound_id_reserved = !env.transport_uid.is_empty();
        if inbound_id_reserved && !self.accept_inbound_id(&env.transport_uid) {
            if source.is_history() {
                self.inner
                    .server_envelopes
                    .lock()
                    .remove(&env.transport_uid);
            }
            self.inner
                .monitor
                .mark_discarded(&env.transport_uid, "duplicate-envelope");
            log::trace!(
                "Ignoring duplicate inbound envelope={}",
                short_binary_id(&env.transport_uid)
            );
            return self.encode_ack(&env.transport_uid, true);
        }

        log::debug!(
            "APP RX message={} group={} type={} env={}B",
            short_binary_id(&env.transport_uid),
            short_binary_id(&env.group_id),
            body_kind(&env),
            bytes.len()
        );

        if let Some(envelope::Body::ReplayStatus(status)) = env.body.as_ref() {
            log::debug!(
                "Received history status active={} scanned={} total={} server_total={}",
                status.active,
                status.scanned,
                status.total,
                status.server_total,
            );
        }

        match env.body.as_ref() {
            Some(envelope::Body::StaticGroup(_)) | Some(envelope::Body::Transport(_)) => {}
            Some(envelope::Body::Ack(ack)) => {
                self.inner.monitor.mark_acknowledged(&ack.uid, ack.ok);
                return self.encode_ack(&env.transport_uid, true);
            }
            Some(envelope::Body::ReplayStatus(status)) => {
                self.apply_replay_status(status);
                let queued = self.queue_control_inbound(env.clone(), source);
                return self.encode_ack(&env.transport_uid, queued);
            }
            Some(envelope::Body::Discovery(payload)) => {
                if let Err(error) = receive_discovery_packet(&payload.packet) {
                    self.inner
                        .monitor
                        .mark_discarded(&env.transport_uid, "invalid-discovery");
                    log::warn!(
                        "Dropping invalid discovery message={}: {}",
                        short_binary_id(&env.transport_uid),
                        error
                    );

                    return self.encode_ack(&env.transport_uid, false);
                }

                let queued = self.queue_control_inbound(env.clone(), source);
                return self.encode_ack(&env.transport_uid, queued);
            }
            _ => {
                log::error!("Invalid envelope body: {:?}", env.body);
                return self.encode_ack(&env.transport_uid, false);
            }
        }
        if source.is_route_history() {
            let inbound = InboundEnvelope {
                envelope: env.clone(),
                source,
            };
            match Self::enqueue_history(&self.inner.tx_inbound, inbound) {
                Ok(()) => {
                    self.wake();
                    return self.encode_ack(&env.transport_uid, true);
                }
                Err(error) => {
                    self.inner
                        .monitor
                        .mark_discarded(&env.transport_uid, "route-history-queue-timeout");
                    self.forget_inbound_id(&env.transport_uid);
                    log::warn!(
                        "Failed to queue route history message={} reason={}",
                        short_binary_id(&env.transport_uid),
                        error
                    );
                    return self.encode_ack(&env.transport_uid, false);
                }
            }
        }
        if matches!(
            source,
            NetworkIngressSource::History
                | NetworkIngressSource::Snapshot
                | NetworkIngressSource::Archive
        ) {
            let inbound = InboundEnvelope {
                envelope: env.clone(),
                source,
            };
            match Self::enqueue_history(&self.inner.tx_inbound, inbound) {
                Ok(()) => {
                    self.wake();
                    return self.encode_ack(&env.transport_uid, true);
                }
                Err(error) => {
                    self.inner
                        .monitor
                        .mark_discarded(&env.transport_uid, "history-queue-timeout");
                    self.forget_inbound_id(&env.transport_uid);
                    log::warn!(
                        "Failed to queue history message={} reason={}",
                        short_binary_id(&env.transport_uid),
                        error
                    );
                    return self.encode_ack(&env.transport_uid, false);
                }
            }
        }
        if source == NetworkIngressSource::Stream {
            if let Err(error) = self.inner.tx_live_inbound.try_send(InboundEnvelope {
                envelope: env.clone(),
                source,
            }) {
                self.inner
                    .monitor
                    .mark_discarded(&env.transport_uid, "live-inbound-queue-full");
                log::warn!(
                    "Failed to queue live inbound message={} reason={}",
                    short_binary_id(&env.transport_uid),
                    queue_error_name(&error)
                );
                self.forget_inbound_id(&env.transport_uid);
                return self.encode_ack(&env.transport_uid, false);
            }
            self.wake();
            return self.encode_ack(&env.transport_uid, true);
        }
        if let Err(error) = self.inner.tx_inbound.try_send(InboundEnvelope {
            envelope: env.clone(),
            source,
        }) {
            self.inner
                .monitor
                .mark_discarded(&env.transport_uid, "inbound-queue-full");
            log::warn!(
                "Failed to queue inbound message={} reason={}",
                short_binary_id(&env.transport_uid),
                queue_error_name(&error)
            );
            self.forget_inbound_id(&env.transport_uid);
            return self.encode_ack(&env.transport_uid, false);
        }
        self.wake();
        self.encode_ack(&env.transport_uid, true)
    }

    fn remember_server_envelope(&self, uid: &[u8], server_id: String) {
        if uid.is_empty() {
            return;
        }
        let mut entries = self.inner.server_envelopes.lock();
        if entries.len() >= INBOUND_DEDUP_CAPACITY
            && let Some(oldest) = entries.keys().next().cloned()
        {
            entries.remove(&oldest);
        }
        entries.insert(uid.to_vec(), server_id);
    }

    pub fn update_server_replay(
        &self,
        server_id: impl Into<String>,
        diagnostics: ServerReplayDiagnostics,
    ) {
        let server_id = server_id.into();
        let mut replay = self.inner.server_replay.lock();
        let prior = replay.get(&server_id).copied().unwrap_or_default();
        replay.insert(
            server_id,
            ServerReplayDiagnostics {
                filtered: diagnostics.filtered.saturating_add(prior.filtered),
                decrypt_failed: prior.decrypt_failed,
                ..diagnostics
            },
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn register_server_replay(&self, server_id: impl Into<String>) {
        self.inner
            .server_replay
            .lock()
            .entry(server_id.into())
            .or_default();
    }

    pub(crate) fn note_server_history_decrypt_failure(&self, uid: &[u8]) {
        let Some(server_id) = self.inner.server_envelopes.lock().remove(uid) else {
            return;
        };
        let mut replay = self.inner.server_replay.lock();
        let diagnostics = replay.entry(server_id).or_default();
        diagnostics.decrypt_failed = diagnostics.decrypt_failed.saturating_add(1);
    }

    pub(crate) fn note_server_history_filtered(&self, uid: &[u8], reason: &str) {
        if reason == "unknown-group-sender" {
            self.forget_inbound_id(uid);
        }
        let Some(server_id) = self.inner.server_envelopes.lock().remove(uid) else {
            return;
        };
        if reason == "unknown-or-disabled-group" {
            self.forget_inbound_id(uid);
        }
        let mut replay = self.inner.server_replay.lock();
        let diagnostics = replay.entry(server_id).or_default();
        diagnostics.filtered = diagnostics.filtered.saturating_add(1);
        log::debug!(
            "Felrax server client history envelope filtered reason={} envelope={}",
            reason,
            short_binary_id(uid)
        );
    }

    pub fn server_replay_diagnostics(&self, server_id: &str) -> Option<ServerReplayDiagnostics> {
        self.inner.server_replay.lock().get(server_id).copied()
    }

    pub fn update_server_connection(
        &self,
        server_id: impl Into<String>,
        state: ServerConnectionState,
    ) {
        self.inner
            .server_connections
            .lock()
            .insert(server_id.into(), state);
        self.wake();
    }

    pub fn server_connection(&self, server_id: &str) -> Option<ServerConnectionState> {
        self.inner.server_connections.lock().get(server_id).copied()
    }

    pub fn stage_server_checkpoint(&self, server_id: String, replay_cache: Vec<u8>) {
        if replay_cache.is_empty() {
            return;
        }
        self.inner
            .pending_server_checkpoints
            .lock()
            .insert(server_id, replay_cache);
        self.wake();
    }

    pub(crate) fn request_server_history_reset(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.clear_pending_server_checkpoints();
            self.inner
                .server_history_reset_generation
                .fetch_add(1, Ordering::AcqRel);
            self.wake();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn server_history_reset_generation(&self) -> usize {
        self.inner
            .server_history_reset_generation
            .load(Ordering::Acquire)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn clear_pending_server_checkpoints(&self) {
        self.inner.pending_server_checkpoints.lock().clear();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn clear_server_checkpoints(&self, server_id: &str) {
        let prefix = format!("{server_id}::");
        self.inner
            .pending_server_checkpoints
            .lock()
            .retain(|checkpoint_id, _| {
                checkpoint_id != server_id && !checkpoint_id.starts_with(&prefix)
            });
    }

    pub(crate) fn has_pending_server_checkpoints(&self) -> bool {
        !self.inner.pending_server_checkpoints.lock().is_empty()
    }

    pub(crate) fn take_pending_server_checkpoints(&self) -> Vec<(String, Vec<u8>)> {
        self.inner
            .pending_server_checkpoints
            .lock()
            .drain()
            .collect()
    }

    pub fn try_recv_inbound(&self) -> Option<InboundEnvelope> {
        self.inner
            .rx_control_inbound
            .try_recv()
            .ok()
            .or_else(|| self.inner.rx_live_inbound.try_recv().ok())
            .or_else(|| self.inner.rx_inbound.try_recv().ok())
    }

    pub fn has_inbound(&self) -> bool {
        !self.inner.rx_control_inbound.is_empty()
            || !self.inner.rx_live_inbound.is_empty()
            || !self.inner.rx_inbound.is_empty()
    }

    pub fn replay_status(&self) -> ReplayStatus {
        *self.inner.replay_status.read()
    }

    pub fn try_replay_status(&self) -> Option<ReplayStatus> {
        self.inner.replay_status.try_read().map(|status| *status)
    }

    pub fn request_chat_history(&self) {
        if !self
            .inner
            .chat_history_requested
            .swap(true, Ordering::AcqRel)
        {
            log::info!("Felrax chat archive requested");
            self.wake();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn chat_history_requested(&self) -> bool {
        self.inner.chat_history_requested.load(Ordering::Acquire)
    }

    pub fn request_route_history(&self) {
        let first_request = !self
            .inner
            .route_history_requested
            .swap(true, Ordering::AcqRel);
        if !first_request {
            return;
        }
        log::info!("Felrax route history requested by Track History panel");
        let mut status = self.inner.route_history_status.write();
        status.requested = true;
        status.completed = false;
        status.failed = false;
        status.attempts = 0;
        status.last_error = None;
        status.scanned = 0;
        status.total = 0;
        drop(status);
        self.wake();
    }

    pub fn route_history_status(&self) -> RouteHistoryStatus {
        self.inner.route_history_status.read().clone()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn route_history_requested(&self) -> bool {
        self.inner.route_history_requested.load(Ordering::Acquire)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn route_history_worker_started(&self) {
        self.inner
            .route_history_workers
            .fetch_add(1, Ordering::AcqRel);
        let mut status = self.inner.route_history_status.write();
        status.active = true;
        status.completed = false;
        drop(status);
        self.wake();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn route_history_attempt_started(&self) {
        let mut status = self.inner.route_history_status.write();
        status.active = true;
        status.completed = false;
        status.failed = false;
        status.attempts = status.attempts.saturating_add(1);
        status.last_error = None;
        drop(status);
        self.wake();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn route_history_attempt_failed(&self, error: impl Into<String>) {
        let mut status = self.inner.route_history_status.write();
        status.active = false;
        status.completed = false;
        status.failed = true;
        status.last_error = Some(error.into());
        drop(status);
        self.wake();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn report_route_history_progress(&self, scanned: usize, total: u64) {
        let mut status = self.inner.route_history_status.write();
        status.active = true;
        status.scanned = scanned as u64;
        status.total = total;
        drop(status);
        self.wake();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn route_history_worker_finished(&self) {
        let remaining = match self.inner.route_history_workers.try_update(
            Ordering::AcqRel,
            Ordering::Acquire,
            |count| Some(count.saturating_sub(1)),
        ) {
            Ok(previous) => previous.saturating_sub(1),
            Err(current) => current,
        };
        let mut status = self.inner.route_history_status.write();
        status.active = remaining > 0;
        if remaining <= 1 && status.requested {
            status.completed = true;
        }
        drop(status);
        self.wake();
    }

    pub fn report_replay_status(&self, active: bool, scanned: u64, total: u64) {
        self.report_replay_status_with_server_total(active, scanned, total, 0);
    }

    pub fn report_replay_status_with_server_total(
        &self,
        active: bool,
        scanned: u64,
        total: u64,
        server_total: u64,
    ) {
        self.apply_replay_status(&ReplayStatus {
            active,
            scanned,
            total,
            server_total,
        });
        self.wake();
    }

    fn apply_replay_status(&self, status: &ReplayStatus) {
        *self.inner.replay_status.write() = *status;
    }

    pub fn monitor(&self) -> NetworkMonitor {
        self.inner.monitor.clone()
    }

    fn accept_inbound_id(&self, id: &[u8]) -> bool {
        let mut state = self.inner.inbound_ids.lock();
        if !state.values.insert(id.to_vec()) {
            return false;
        }
        state.order.push_back(id.to_vec());
        while state.order.len() > INBOUND_DEDUP_CAPACITY {
            if let Some(oldest) = state.order.pop_front() {
                state.values.remove(&oldest);
            }
        }
        true
    }

    pub(crate) fn forget_inbound_id(&self, id: &[u8]) {
        if id.is_empty() {
            return;
        }
        let mut state = self.inner.inbound_ids.lock();
        if state.values.remove(id)
            && let Some(position) = state.order.iter().position(|value| value.as_slice() == id)
        {
            state.order.remove(position);
        }
    }

    pub fn register_transport(&self, transport_id: u64) -> Receiver<Vec<u8>> {
        self.register_transport_with_wake(transport_id, None)
    }

    /// Register a transport and optionally wake its consumer when bytes are queued.
    pub fn register_transport_with_wake(
        &self,
        transport_id: u64,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Receiver<Vec<u8>> {
        let (tx, rx) = bounded(TRANSPORT_CAPACITY);
        let transport = TransportSink {
            envelopes: tx,
            wake,
        };
        let mut state = self.inner.transports.lock();
        remove_expired(&mut state.outbox);
        while let Some(mut queued) = state.outbox.pop_front() {
            if queued.retry_at > now_ts().seconds.max(0) as u64 {
                state.outbox.push_front(queued);
                break;
            }
            match transport.try_send(queued.bytes) {
                Ok(()) => notify_dispatched(queued.tracking.take(), 1),
                Err(TrySendError::Full(bytes)) | Err(TrySendError::Disconnected(bytes)) => {
                    queued.bytes = bytes;
                    queued.attempts = queued.attempts.saturating_add(1);
                    queued.retry_at = retry_deadline(queued.attempts);
                    notify_retried(queued.tracking.as_ref(), queued.attempts);
                    state.outbox.push_front(queued);
                    break;
                }
            }
        }
        state.active.insert(transport_id, transport);
        rx
    }

    pub fn unregister_transport(&self, transport_id: u64) {
        self.inner.transports.lock().active.remove(&transport_id);
    }

    pub fn flush_transport(&self, transport_id: u64) {
        let mut state = self.inner.transports.lock();
        remove_expired(&mut state.outbox);
        let Some(transport) = state.active.get(&transport_id).cloned() else {
            return;
        };
        while let Some(mut queued) = state.outbox.pop_front() {
            if queued.retry_at > now_ts().seconds.max(0) as u64 {
                state.outbox.push_front(queued);
                break;
            }
            match transport.try_send(queued.bytes) {
                Ok(()) => notify_dispatched(queued.tracking.take(), 1),
                Err(TrySendError::Full(bytes)) => {
                    queued.bytes = bytes;
                    queued.attempts = queued.attempts.saturating_add(1);
                    queued.retry_at = retry_deadline(queued.attempts);
                    notify_retried(queued.tracking.as_ref(), queued.attempts);
                    state.outbox.push_front(queued);
                    break;
                }
                Err(TrySendError::Disconnected(bytes)) => {
                    queued.bytes = bytes;
                    queued.attempts = queued.attempts.saturating_add(1);
                    queued.retry_at = retry_deadline(queued.attempts);
                    notify_retried(queued.tracking.as_ref(), queued.attempts);
                    state.outbox.push_front(queued);
                    state.active.remove(&transport_id);
                    break;
                }
            }
        }
    }

    pub fn transport_status(&self) -> TransportStatus {
        let state = self.inner.transports.lock();
        TransportStatus {
            active_transports: state.active.len(),
            pending_envelopes: state.outbox.len(),
        }
    }

    pub fn send_envelope(&self, env: Envelope) -> PublishDisposition {
        self.send_envelope_with_policy(env, None, PublishPolicy::default())
    }

    pub fn send_envelope_tracked(
        &self,
        env: Envelope,
        tracking: Option<(PublishObserver, GroupId)>,
    ) -> PublishDisposition {
        self.send_envelope_with_policy(env, tracking, PublishPolicy::default())
    }

    pub fn send_envelope_with_policy(
        &self,
        env: Envelope,
        tracking: Option<(PublishObserver, GroupId)>,
        policy: PublishPolicy,
    ) -> PublishDisposition {
        log::trace!(
            "Core publishing message={} group={} body={}",
            short_binary_id(&env.transport_uid),
            short_binary_id(&env.group_id),
            body_kind(&env)
        );
        let bytes = match self.encode_envelope(&env) {
            Ok(bytes) => bytes,
            Err(err) => {
                log::error!(
                    "Failed to encode outbound message={}: {err}",
                    short_binary_id(&env.transport_uid)
                );
                notify_failed(tracking, format!("envelope encoding failed: {err}"));
                self.inner.monitor.record_outbound(
                    &env,
                    env.encoded_len(),
                    NetworkEventStatus::Failed,
                );
                return PublishDisposition::Failed;
            }
        };
        let queued = queued_envelope(bytes.clone(), tracking, policy);
        let mut state = self.inner.transports.lock();
        let mut delivered = 0;
        state
            .active
            .retain(|_, transport| match transport.try_send(bytes.clone()) {
                Ok(()) => {
                    delivered += 1;
                    true
                }
                Err(TrySendError::Full(_)) => true,
                Err(TrySendError::Disconnected(_)) => false,
            });
        // Success here means at least one local transport queue accepted bytes.
        // Full queues on other transports are not given independent retry entries,
        // and no remote acknowledgement has been observed at this point.
        let disposition = if delivered > 0 {
            notify_dispatched(queued.tracking, delivered);
            PublishDisposition::Delivered {
                transports: delivered,
            }
        } else {
            enqueue_smart(&mut state.outbox, queued)
        };
        drop(state);
        let status = match disposition {
            PublishDisposition::Delivered { transports } => {
                NetworkEventStatus::Delivered { transports }
            }
            PublishDisposition::Queued => NetworkEventStatus::Queued,
            PublishDisposition::Coalesced => NetworkEventStatus::Coalesced,
            PublishDisposition::Failed => NetworkEventStatus::Failed,
        };
        self.inner
            .monitor
            .record_outbound(&env, bytes.len(), status);
        disposition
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

fn queued_envelope(
    bytes: Vec<u8>,
    tracking: Option<(PublishObserver, GroupId)>,
    policy: PublishPolicy,
) -> QueuedEnvelope {
    QueuedEnvelope {
        bytes,
        snapshot_key: policy.coalesce_key,
        expires_at: policy.expires_at,
        attempts: 0,
        retry_at: 0,
        tracking,
    }
}

fn retry_deadline(attempt: u32) -> u64 {
    let shift = attempt.saturating_sub(1).min(6);
    now_ts().seconds.max(0) as u64 + (1_u64 << shift)
}

fn enqueue_smart(
    outbox: &mut VecDeque<QueuedEnvelope>,
    mut queued: QueuedEnvelope,
) -> PublishDisposition {
    remove_expired(outbox);
    let now = now_ts().seconds.max(0) as u64;
    if queued.expires_at != 0 && queued.expires_at < now {
        notify_expired(
            queued.tracking.take(),
            "queued envelope already expired".to_owned(),
        );
        return PublishDisposition::Failed;
    }
    if let Some(key) = queued.snapshot_key.as_ref()
        && let Some(existing) = outbox
            .iter_mut()
            .find(|item| item.snapshot_key.as_ref() == Some(key))
    {
        notify_failed(
            existing.tracking.take(),
            "superseded by a newer snapshot".to_owned(),
        );
        *existing = queued;
        notify_queued(existing.tracking.as_ref());
        return PublishDisposition::Coalesced;
    }
    while outbox.len() >= OUTBOX_CAPACITY {
        if let Some(dropped) = outbox.pop_front() {
            notify_failed(dropped.tracking, "core outbox capacity exceeded".to_owned());
        }
    }
    outbox.push_back(queued);
    notify_queued(outbox.back().and_then(|item| item.tracking.as_ref()));
    PublishDisposition::Queued
}

fn remove_expired(outbox: &mut VecDeque<QueuedEnvelope>) {
    let now = now_ts().seconds.max(0) as u64;
    let mut retained = VecDeque::with_capacity(outbox.len());
    while let Some(item) = outbox.pop_front() {
        if item.expires_at == 0 || item.expires_at >= now {
            retained.push_back(item);
        } else {
            notify_expired(item.tracking, "queued envelope expired".to_owned());
        }
    }
    *outbox = retained;
}

fn notify_queued(tracking: Option<&(PublishObserver, GroupId)>) {
    if let Some((observer, group_id)) = tracking {
        observer.update(*group_id, PublishUpdateKind::Queued);
    }
}

fn notify_dispatched(tracking: Option<(PublishObserver, GroupId)>, transports: usize) {
    if let Some((observer, group_id)) = tracking {
        observer.update(group_id, PublishUpdateKind::Dispatched { transports });
    }
}

fn notify_retried(tracking: Option<&(PublishObserver, GroupId)>, attempt: u32) {
    if let Some((observer, group_id)) = tracking {
        observer.update(*group_id, PublishUpdateKind::Retried { attempt });
    }
}

fn notify_expired(tracking: Option<(PublishObserver, GroupId)>, reason: String) {
    if let Some((observer, group_id)) = tracking {
        observer.update(group_id, PublishUpdateKind::Expired { reason });
    }
}

fn notify_failed(tracking: Option<(PublishObserver, GroupId)>, reason: String) {
    if let Some((observer, group_id)) = tracking {
        observer.update(group_id, PublishUpdateKind::Failed { reason });
    }
}

fn body_kind(env: &Envelope) -> &'static str {
    match env.body.as_ref() {
        Some(envelope::Body::Ack(_)) => "ack",
        Some(envelope::Body::ReplayStatus(_)) => "replay_status",
        Some(envelope::Body::Discovery(_)) => "discovery",
        Some(envelope::Body::StaticGroup(_)) => "static_group",
        Some(envelope::Body::Transport(_)) => "transport",
        None => "none",
    }
}

fn queue_error_name<T>(error: &TrySendError<T>) -> &'static str {
    match error {
        TrySendError::Full(_) => "full",
        TrySendError::Disconnected(_) => "disconnected",
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Ack, Arc, Envelope, NetworkBus, NetworkIngressSource, PublishDisposition, PublishObserver,
        PublishPolicy, PublishUpdateKind, TRANSPORT_CAPACITY, TransportStatus, UNSET,
        encode_group_id, envelope, now_ts,
    };
    use crate::{
        felrax_discovery::{DiscoveryPacket, GroupPresence, discovery_packet},
        felrax_message::{DiscoveryPayload, StaticGroupPayload, Version},
    };
    use prost::Message as _;
    use std::sync::atomic::{AtomicUsize, Ordering};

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
