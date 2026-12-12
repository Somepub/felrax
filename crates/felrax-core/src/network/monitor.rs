//! Monitor handling for the core network layer.

use crate::felrax_message;
use crate::{
    diagnostics::short_binary_id,
    felrax_discovery::{DiscoveryPacket, discovery_packet},
    felrax_message::{ApplicationContent, Envelope, command::Cmd, envelope},
    group::{GroupId, UNSET, decode_group_id, display_group_id},
    map::RestoredMapObject,
    time::format_timestamp_local,
};
use parking_lot::Mutex;
use prost::Message as _;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};
use web_time::{SystemTime, UNIX_EPOCH};

const EVENT_CAPACITY: usize = 2_048;
const OUTBOUND_ID_CAPACITY: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NetworkIngressSource {
    Stream,
    History,
    #[serde(rename = "route-history", alias = "routeHistory")]
    RouteHistory,
    Snapshot,
    Archive,
    Cache,
    Control,
}

impl NetworkIngressSource {
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::History => "history",
            Self::RouteHistory => "route-history",
            Self::Snapshot => "snapshot",
            Self::Archive => "archive",
            Self::Cache => "cache",
            Self::Control => "control",
        }
    }

    pub const fn is_history(self) -> bool {
        matches!(
            self,
            Self::History | Self::RouteHistory | Self::Snapshot | Self::Archive
        )
    }

    /// Returns whether this envelope was restored from server history, a snapshot, an archive, or cache.
    pub const fn is_replay(self) -> bool {
        matches!(
            self,
            Self::History | Self::RouteHistory | Self::Snapshot | Self::Archive | Self::Cache
        )
    }

    pub const fn is_route_history(self) -> bool {
        matches!(self, Self::RouteHistory)
    }

    pub const fn is_snapshot(self) -> bool {
        matches!(self, Self::Snapshot)
    }

    pub const fn is_archive(self) -> bool {
        matches!(self, Self::Archive)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NetworkDirection {
    Inbound,
    Outbound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    tag = "type",
    rename_all_fields = "camelCase"
)]
pub enum NetworkEventStatus {
    Received,
    Acknowledged { ok: bool },
    Delivered { transports: usize },
    Queued,
    Coalesced,
    Deferred { reason: String },
    Replayed,
    Failed,
    Discarded { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkEvent {
    pub sequence: u64,
    pub observed_at_ms: u64,
    pub message_id: String,
    pub direction: NetworkDirection,
    pub source: NetworkIngressSource,
    pub status: NetworkEventStatus,
    pub message_type: String,
    pub group_id: Option<GroupId>,
    pub group_ids: Vec<GroupId>,
    pub payload_bytes: usize,
    pub envelope_bytes: usize,
    pub self_sent: bool,
    pub protobuf_detail: String,
    transport_uid: Vec<u8>,
    discovery_key: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkTotals {
    pub inbound_count: u64,
    pub inbound_bytes: u64,
    pub outbound_count: u64,
    pub outbound_bytes: u64,
    pub omitted_events: u64,
    pub discarded_count: u64,
    pub discarded_bytes: u64,
}

impl NetworkTotals {
    pub fn total_count(self) -> u64 {
        self.inbound_count.saturating_add(self.outbound_count)
    }

    pub fn total_bytes(self) -> u64 {
        self.inbound_bytes.saturating_add(self.outbound_bytes)
    }
}

#[derive(Clone, Default)]
pub struct NetworkMonitor {
    inner: Arc<Mutex<MonitorState>>,
}

#[derive(Default)]
struct MonitorState {
    events: VecDeque<Arc<NetworkEvent>>,
    totals: NetworkTotals,
    next_sequence: u64,
    outbound_ids: HashSet<Vec<u8>>,
    outbound_order: VecDeque<Vec<u8>>,
    outbound_events: HashMap<Vec<u8>, Arc<NetworkEvent>>,
}

#[derive(Clone, Default)]
pub struct NetworkMonitorSnapshot {
    pub events: Vec<Arc<NetworkEvent>>,
    pub totals: NetworkTotals,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkEventWire {
    pub sequence: u64,
    pub observed_at_ms: u64,
    pub message_id: String,
    pub direction: NetworkDirection,
    pub source: NetworkIngressSource,
    pub status: NetworkEventStatus,
    pub message_type: String,
    pub group_id: Option<String>,
    pub group_ids: Vec<String>,
    pub payload_bytes: usize,
    pub envelope_bytes: usize,
    pub self_sent: bool,
    pub protobuf_detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkMonitorSnapshotWire {
    pub events: Vec<NetworkEventWire>,
    pub totals: NetworkTotals,
}

impl NetworkMonitor {
    pub fn record_inbound(
        &self,
        envelope: &Envelope,
        envelope_bytes: usize,
        source: NetworkIngressSource,
    ) {
        let mut state = self.inner.lock();
        let self_sent = state.outbound_ids.contains(&envelope.transport_uid);
        let mut event = event_from_envelope(
            &mut state,
            envelope,
            envelope_bytes,
            NetworkDirection::Inbound,
            source,
            NetworkEventStatus::Received,
            self_sent,
        );
        if self_sent
            && let Some(outbound) = state.outbound_events.get(envelope.transport_uid.as_slice())
            && outbound.message_type.starts_with("app/")
        {
            event.message_type.clone_from(&outbound.message_type);
            event.group_id = outbound.group_id;
            event.group_ids.clone_from(&outbound.group_ids);
            event.protobuf_detail.clone_from(&outbound.protobuf_detail);
        }
        state.totals.inbound_count = state.totals.inbound_count.saturating_add(1);
        state.totals.inbound_bytes = state
            .totals
            .inbound_bytes
            .saturating_add(envelope_bytes as u64);
        push_event(&mut state, event);
        if self_sent {
            let _ = mark_latest_discarded(&mut state, "self-echo");
        } else {
            supersede_previous_discovery(&mut state);
        }
    }

    pub fn annotate_inbound_application(
        &self,
        transport_uid: &[u8],
        content: &ApplicationContent,
        group_id: Option<GroupId>,
    ) {
        let mut state = self.inner.lock();
        let Some(slot) = state.events.iter().rposition(|event| {
            event.direction == NetworkDirection::Inbound
                && event.transport_uid.as_slice() == transport_uid
        }) else {
            return;
        };
        let mut event = (*state.events[slot]).clone();
        event.message_type = application_message_type(content);
        event.protobuf_detail = application_protobuf_detail(content, None);
        if let Some(group_id) = group_id {
            event.group_id = Some(group_id);
            event.group_ids = vec![group_id];
        }
        state.events[slot] = Arc::new(event);
    }

    pub fn record_invalid_inbound(&self, envelope_bytes: usize, source: NetworkIngressSource) {
        let mut state = self.inner.lock();
        let event = NetworkEvent {
            sequence: next_sequence(&mut state),
            observed_at_ms: now_millis(),
            message_id: "invalid".to_owned(),
            direction: NetworkDirection::Inbound,
            source,
            status: NetworkEventStatus::Discarded {
                reason: "invalid-envelope".to_owned(),
            },
            message_type: "invalid-envelope".to_owned(),
            group_id: None,
            group_ids: Vec::new(),
            payload_bytes: envelope_bytes,
            envelope_bytes,
            self_sent: false,
            protobuf_detail: format!("Invalid protobuf envelope ({envelope_bytes} bytes)"),
            transport_uid: Vec::new(),
            discovery_key: None,
        };
        state.totals.inbound_count = state.totals.inbound_count.saturating_add(1);
        state.totals.inbound_bytes = state
            .totals
            .inbound_bytes
            .saturating_add(envelope_bytes as u64);
        state.totals.discarded_count = state.totals.discarded_count.saturating_add(1);
        state.totals.discarded_bytes = state
            .totals
            .discarded_bytes
            .saturating_add(envelope_bytes as u64);
        push_event(&mut state, event);
    }

    pub fn mark_discarded(&self, transport_uid: &[u8], reason: impl Into<String>) -> bool {
        let mut state = self.inner.lock();
        let Some(slot) = state
            .events
            .iter()
            .rposition(|event| event.transport_uid.as_slice() == transport_uid)
        else {
            return false;
        };
        let mut event = (*state.events[slot]).clone();
        let was_discarded = matches!(event.status, NetworkEventStatus::Discarded { .. });
        let reason = reason.into();
        if let NetworkEventStatus::Discarded { reason: previous } = &event.status {
            let can_refine = previous == "self-echo"
                && (reason == "superseded-pli" || reason == "superseded-transient");
            if !can_refine {
                return false;
            }
        }
        event.status = NetworkEventStatus::Discarded {
            reason: reason.clone(),
        };
        if let Some((detail, _)) = event.protobuf_detail.split_once("\n\nDiscarded:") {
            event.protobuf_detail = format!("{detail}\n\nDiscarded: {reason}");
        } else {
            event.protobuf_detail = format!("{}\n\nDiscarded: {reason}", event.protobuf_detail);
        }
        if !was_discarded {
            state.totals.discarded_count = state.totals.discarded_count.saturating_add(1);
            state.totals.discarded_bytes = state
                .totals
                .discarded_bytes
                .saturating_add(event.envelope_bytes as u64);
        }
        let event = Arc::new(event);
        state.events[slot] = event.clone();
        if event.direction == NetworkDirection::Outbound {
            state
                .outbound_events
                .insert(event.transport_uid.clone(), event);
        }
        true
    }

    pub(crate) fn mark_self_sent(&self, transport_uid: &[u8]) -> bool {
        let mut state = self.inner.lock();
        let Some(slot) = state
            .events
            .iter()
            .rposition(|event| event.transport_uid.as_slice() == transport_uid)
        else {
            return false;
        };
        let mut event = (*state.events[slot]).clone();
        event.self_sent = true;
        state.events[slot] = Arc::new(event);
        true
    }

    pub fn mark_deferred(&self, transport_uid: &[u8], reason: impl Into<String>) -> bool {
        self.update_status(
            transport_uid,
            NetworkEventStatus::Deferred {
                reason: reason.into(),
            },
        )
    }

    pub fn mark_replayed(&self, transport_uid: &[u8]) -> bool {
        self.update_status(transport_uid, NetworkEventStatus::Replayed)
    }

    pub fn mark_acknowledged(&self, transport_uid: &[u8], ok: bool) -> bool {
        self.update_status(transport_uid, NetworkEventStatus::Acknowledged { ok })
    }

    fn update_status(&self, transport_uid: &[u8], status: NetworkEventStatus) -> bool {
        let mut state = self.inner.lock();
        let Some(slot) = state
            .events
            .iter()
            .rposition(|event| event.transport_uid.as_slice() == transport_uid)
        else {
            return false;
        };
        let mut event = (*state.events[slot]).clone();
        event.status = status;
        state.events[slot] = Arc::new(event);
        true
    }

    pub fn record_outbound(
        &self,
        envelope: &Envelope,
        envelope_bytes: usize,
        status: NetworkEventStatus,
    ) {
        let mut state = self.inner.lock();
        remember_outbound_id(&mut state, envelope.transport_uid.clone());
        let event = event_from_envelope(
            &mut state,
            envelope,
            envelope_bytes,
            NetworkDirection::Outbound,
            NetworkIngressSource::Control,
            status,
            true,
        );
        state.totals.outbound_count = state.totals.outbound_count.saturating_add(1);
        state.totals.outbound_bytes = state
            .totals
            .outbound_bytes
            .saturating_add(envelope_bytes as u64);
        let transport_uid = event.transport_uid.clone();
        let event = push_event(&mut state, event);
        state.outbound_events.insert(transport_uid, event);
    }

    pub fn record_cache_restore(&self, objects: usize) {
        if objects == 0 {
            return;
        }
        let mut state = self.inner.lock();
        let sequence = next_sequence(&mut state);
        push_event(
            &mut state,
            NetworkEvent {
                sequence,
                observed_at_ms: now_millis(),
                message_id: format!("cache-{sequence}"),
                direction: NetworkDirection::Inbound,
                source: NetworkIngressSource::Cache,
                status: NetworkEventStatus::Received,
                message_type: "cache/map-objects".to_owned(),
                group_id: None,
                group_ids: Vec::new(),
                payload_bytes: 0,
                envelope_bytes: 0,
                self_sent: false,
                protobuf_detail: format!("Restoring {objects} map object(s) from local cache"),
                transport_uid: Vec::new(),
                discovery_key: None,
            },
        );
    }

    pub(crate) fn record_cache_restore_item(&self, item: &RestoredMapObject) {
        let mut state = self.inner.lock();
        let sequence = next_sequence(&mut state);
        let group_id = item.groups.first().copied();
        let mut detail = vec![
            "Restored from local cache".to_owned(),
            format!("Object: {}", item.object_id),
            format!("Kind: {}", item.kind),
            format!("Sender: {}", item.sender_uid),
            format!("Updated at: {}", format_timestamp_local(item.updated_at)),
        ];
        if let Some(received_at) = item.received_at {
            detail.push(format!(
                "Received at: {}",
                format_timestamp_local(received_at)
            ));
        }
        if let Some((latitude, longitude)) = item.position {
            detail.push(format!("Location: {latitude:.7}, {longitude:.7}"));
        }
        if let Some(callsign) = item
            .callsign
            .as_deref()
            .filter(|callsign| !callsign.is_empty())
        {
            detail.push(format!("Callsign: {callsign}"));
        }
        push_event(
            &mut state,
            NetworkEvent {
                sequence,
                observed_at_ms: now_millis(),
                message_id: format!("cache-object-{}", item.object_id),
                direction: NetworkDirection::Inbound,
                source: NetworkIngressSource::Cache,
                status: NetworkEventStatus::Received,
                message_type: format!("cache/map-object/{}", item.kind),
                group_id,
                group_ids: item.groups.clone(),
                payload_bytes: item.encoded_size,
                envelope_bytes: 0,
                self_sent: false,
                protobuf_detail: detail.join("\n"),
                transport_uid: Vec::new(),
                discovery_key: None,
            },
        );
    }

    pub(crate) fn complete_cache_restore(&self, objects: usize) {
        let mut state = self.inner.lock();
        let Some(slot) = state
            .events
            .iter()
            .rposition(|event| event.message_type == "cache/map-objects")
        else {
            return;
        };
        let mut event = (*state.events[slot]).clone();
        let duration_ms = now_millis().saturating_sub(event.observed_at_ms);
        event.protobuf_detail = format!(
            "Restored {objects} map object(s) from local cache\nDuration: {duration_ms} ms"
        );
        state.events[slot] = Arc::new(event);
        log::info!(
            "Local map cache applied objects={} elapsed_ms={duration_ms}",
            objects
        );
    }

    pub fn annotate_application(
        &self,
        transport_uid: &[u8],
        group_id: GroupId,
        content: &ApplicationContent,
        sequence: u64,
    ) {
        let mut state = self.inner.lock();
        let message_type = application_message_type(content);
        let decoded = application_protobuf_detail(content, Some(sequence));
        let mut outbound_event = None;
        for event in &mut state.events {
            if event.transport_uid != transport_uid {
                continue;
            }
            let is_outbound = {
                let event_data = Arc::make_mut(event);
                event_data.message_type.clone_from(&message_type);
                event_data.group_id = Some(group_id);
                event_data.group_ids = vec![group_id];
                event_data.protobuf_detail.clone_from(&decoded);
                event_data.direction == NetworkDirection::Outbound
            };
            if is_outbound {
                outbound_event = Some((event.transport_uid.clone(), event.clone()));
            }
        }
        if let Some((transport_uid, event)) = outbound_event {
            state.outbound_events.insert(transport_uid, event);
        }
    }

    pub fn snapshot(&self) -> NetworkMonitorSnapshot {
        let state = self.inner.lock();
        NetworkMonitorSnapshot {
            events: state.events.iter().cloned().collect(),
            totals: state.totals,
        }
    }

    pub fn wire_snapshot(&self) -> NetworkMonitorSnapshotWire {
        let snapshot = self.snapshot();
        NetworkMonitorSnapshotWire {
            events: snapshot
                .events
                .iter()
                .map(|event| NetworkEventWire::from(event.as_ref()))
                .collect(),
            totals: snapshot.totals,
        }
    }

    pub fn replace_wire_snapshot(&self, snapshot: NetworkMonitorSnapshotWire) {
        let mut state = self.inner.lock();
        state.outbound_events.clear();
        state.events = snapshot
            .events
            .into_iter()
            .filter_map(NetworkEvent::from_wire)
            .map(Arc::new)
            .collect();
        while state.events.len() > EVENT_CAPACITY {
            state.events.pop_front();
        }
        state.totals = snapshot.totals;
        state.next_sequence = state
            .events
            .back()
            .map_or(0, |event| event.sequence.saturating_add(1));
    }

    pub fn apply_wire_event(&self, event: NetworkEventWire, totals: NetworkTotals) {
        let Some(event) = NetworkEvent::from_wire(event) else {
            return;
        };
        let mut state = self.inner.lock();
        if state
            .events
            .back()
            .is_some_and(|current| current.sequence >= event.sequence)
        {
            return;
        }
        state.next_sequence = state.next_sequence.max(event.sequence.saturating_add(1));
        state.totals = totals;
        push_event(&mut state, event);
    }

    pub fn clear(&self) {
        let mut state = self.inner.lock();
        state.events.clear();
        state.outbound_events.clear();
        state.totals = NetworkTotals::default();
    }
}

impl From<&NetworkEvent> for NetworkEventWire {
    fn from(event: &NetworkEvent) -> Self {
        Self {
            sequence: event.sequence,
            observed_at_ms: event.observed_at_ms,
            message_id: event.message_id.clone(),
            direction: event.direction,
            source: event.source,
            status: event.status.clone(),
            message_type: event.message_type.clone(),
            group_id: event.group_id.map(display_group_id),
            group_ids: event
                .group_ids
                .iter()
                .copied()
                .map(display_group_id)
                .collect(),
            payload_bytes: event.payload_bytes,
            envelope_bytes: event.envelope_bytes,
            self_sent: event.self_sent,
            protobuf_detail: event.protobuf_detail.clone(),
        }
    }
}

impl NetworkEvent {
    fn from_wire(event: NetworkEventWire) -> Option<Self> {
        let parse = |value: &str| u128::from_str_radix(value.trim_start_matches("0x"), 16).ok();
        let group_id = event.group_id.as_deref().and_then(parse);
        let group_ids = event
            .group_ids
            .iter()
            .filter_map(|value| parse(value))
            .collect();
        Some(Self {
            sequence: event.sequence,
            observed_at_ms: event.observed_at_ms,
            message_id: event.message_id,
            direction: event.direction,
            source: event.source,
            status: event.status,
            message_type: event.message_type,
            group_id,
            group_ids,
            payload_bytes: event.payload_bytes,
            envelope_bytes: event.envelope_bytes,
            self_sent: event.self_sent,
            protobuf_detail: event.protobuf_detail,
            transport_uid: Vec::new(),
            discovery_key: None,
        })
    }
}

fn event_from_envelope(
    state: &mut MonitorState,
    envelope: &Envelope,
    envelope_bytes: usize,
    direction: NetworkDirection,
    source: NetworkIngressSource,
    status: NetworkEventStatus,
    self_sent: bool,
) -> NetworkEvent {
    let metadata = message_metadata(envelope);
    NetworkEvent {
        sequence: next_sequence(state),
        observed_at_ms: now_millis(),
        message_id: short_binary_id(&envelope.transport_uid),
        direction,
        source,
        status,
        message_type: metadata.message_type,
        group_id: metadata.group_id,
        group_ids: metadata.group_ids,
        payload_bytes: payload_bytes(envelope),
        envelope_bytes,
        self_sent,
        protobuf_detail: metadata.protobuf_detail,
        transport_uid: envelope.transport_uid.clone(),
        discovery_key: discovery_identity_key(envelope),
    }
}

struct EventMetadata {
    message_type: String,
    group_id: Option<GroupId>,
    group_ids: Vec<GroupId>,
    protobuf_detail: String,
}

fn message_metadata(envelope: &Envelope) -> EventMetadata {
    let mut group_id = decode_group_id(&envelope.group_id).filter(|group_id| *group_id != UNSET);
    let mut group_ids = group_id.into_iter().collect::<Vec<_>>();
    let mut decoded_detail = None;
    let message_type = match envelope.body.as_ref() {
        Some(envelope::Body::Discovery(payload)) => {
            DiscoveryPacket::decode(payload.packet.as_slice())
                .ok()
                .map_or_else(
                    || "discovery/unknown".to_owned(),
                    |packet| {
                        decoded_detail = Some(discovery_packet_detail(&packet));
                        match packet.body.as_ref() {
                            Some(discovery_packet::Body::Announcement(_)) => {
                                "discovery/announcement"
                            }
                            Some(discovery_packet::Body::Invite(invite)) => {
                                group_id = decode_group_id(&invite.group_id);
                                group_ids = group_id.into_iter().collect();
                                if invite.roster_sync {
                                    "discovery/roster-sync"
                                } else {
                                    "discovery/invite"
                                }
                            }
                            Some(discovery_packet::Body::Presence(presence)) => {
                                group_ids = presence
                                    .group_ids
                                    .iter()
                                    .filter_map(|group_id| decode_group_id(group_id))
                                    .collect();
                                group_id = group_ids.first().copied();
                                "discovery/presence"
                            }
                            Some(discovery_packet::Body::InviteDecision(decision)) => {
                                group_id = decode_group_id(&decision.group_id);
                                group_ids = group_id.into_iter().collect();
                                "discovery/invite-decision"
                            }
                            Some(discovery_packet::Body::GroupEvent(event)) => {
                                group_id = decode_group_id(&event.group_id);
                                group_ids = group_id.into_iter().collect();
                                "discovery/group-event"
                            }
                            Some(discovery_packet::Body::Sealed(_)) => "discovery/sealed",
                            None => "discovery/unknown",
                        }
                        .to_owned()
                    },
                )
        }
        Some(envelope::Body::StaticGroup(_)) => "static/application".to_owned(),
        Some(envelope::Body::Transport(_)) => "transport/application".to_owned(),
        Some(envelope::Body::ReplayStatus(_)) => "control/replay-status".to_owned(),
        Some(envelope::Body::Ack(_)) => "control/ack".to_owned(),
        None => "empty".to_owned(),
    };
    let outer = envelope_protobuf_detail(envelope);
    let protobuf_detail = decoded_detail
        .map(|decoded| format!("{outer}\n\nDiscovery packet:\n{decoded}"))
        .unwrap_or(outer);
    EventMetadata {
        message_type,
        group_id,
        group_ids,
        protobuf_detail,
    }
}

fn envelope_protobuf_detail(envelope: &Envelope) -> String {
    let mut lines = vec![
        format!("Version: {}", envelope.version),
        format!("Transport ID: {}", compact_bytes(&envelope.transport_uid)),
        format!("Group ID: {}", compact_bytes(&envelope.group_id)),
    ];
    match envelope.body.as_ref() {
        Some(envelope::Body::Discovery(payload)) => {
            lines.push("Body: discovery".to_owned());
            lines.push(format!("Packet: {}", compact_bytes(&payload.packet)));
        }
        Some(envelope::Body::StaticGroup(payload)) => {
            lines.push("Body: static group".to_owned());
            lines.push(format!("Key ID: {}", compact_bytes(&payload.key_id)));
            lines.push(format!(
                "Sender: {}",
                compact_bytes(&payload.sender_device_id)
            ));
            lines.push(format!("Sequence: {}", payload.sequence));
            lines.push(format!(
                "Ciphertext: {}",
                compact_bytes(&payload.ciphertext)
            ));
        }
        Some(envelope::Body::Transport(payload)) => {
            lines.push("Body: transport".to_owned());
            lines.push(format!(
                "Sender: {}",
                compact_bytes(&payload.sender_device_id)
            ));
            lines.push(format!("Sequence: {}", payload.sequence));
            lines.push(format!("Payload: {}", compact_bytes(&payload.payload)));
        }
        Some(envelope::Body::ReplayStatus(payload)) => {
            lines.push("Body: replay status".to_owned());
            lines.push(format!("Active: {}", payload.active));
            lines.push(format!("Scanned: {}", payload.scanned));
            lines.push(format!("Total: {}", payload.total));
            if payload.server_total > 0 {
                lines.push(format!("Server total: {}", payload.server_total));
            }
        }
        Some(envelope::Body::Ack(payload)) => {
            lines.push("Body: acknowledgement".to_owned());
            lines.push(format!("Acknowledged ID: {}", compact_bytes(&payload.uid)));
            lines.push(format!("OK: {}", payload.ok));
        }
        None => lines.push("Body: none".to_owned()),
    }
    lines.join("\n")
}

fn discovery_packet_detail(packet: &DiscoveryPacket) -> String {
    let mut lines = vec![format!("Version: {}", packet.version)];
    match packet.body.as_ref() {
        Some(discovery_packet::Body::Announcement(announcement)) => {
            lines.push("Type: announcement".to_owned());
            lines.push(format!(
                "Discovery ID: {}",
                compact_bytes(&announcement.discovery_id)
            ));
            lines.push(format!("Name: {}", announcement.display_name));
            lines.push(format!(
                "Expires at: {}",
                format_timestamp_local(announcement.expires_at)
            ));
        }
        Some(discovery_packet::Body::Presence(presence)) => {
            lines.push("Type: presence".to_owned());
            lines.push(format!("Member ID: {}", compact_bytes(&presence.member_id)));
            lines.push(format!("Groups: {}", presence.group_ids.len()));
            lines.push(format!(
                "Observed at: {}",
                format_timestamp_local(presence.observed_at)
            ));
            lines.push(format!(
                "Expires at: {}",
                format_timestamp_local(presence.expires_at)
            ));
        }
        Some(discovery_packet::Body::Invite(invite)) => {
            lines.push(if invite.roster_sync {
                "Type: group roster sync".to_owned()
            } else {
                "Type: group invite".to_owned()
            });
            lines.push(format!("Group ID: {}", compact_bytes(&invite.group_id)));
            lines.push(format!("Group: {}", invite.group_name));
            lines.push(format!("Protocol: {:?}", invite.protocol));
            lines.push(format!("Members: {}", invite.members.len()));
            if invite.roster_sync {
                lines.push(format!(
                    "Mode: {}",
                    if invite.full_roster {
                        "full snapshot"
                    } else {
                        "delta"
                    }
                ));
                lines.push(format!("Roster revision: {}", invite.roster_revision));
                lines.push(format!(
                    "Removed members: {}",
                    invite.removed_device_ids.len()
                ));
            } else {
                lines.push(format!("Welcome: {} B", invite.welcome.len()));
                lines.push(format!(
                    "Key packages: {}",
                    invite.static_key_packages.len()
                ));
                lines.push(format!("Audit entries: {}", invite.audit_log.len()));
            }
            lines.push(format!(
                "Expires at: {}",
                format_timestamp_local(invite.expires_at)
            ));
        }
        Some(discovery_packet::Body::InviteDecision(decision)) => {
            lines.push("Type: invite decision".to_owned());
            lines.push(format!("Invite ID: {}", compact_bytes(&decision.invite_id)));
            lines.push(format!("Group ID: {}", compact_bytes(&decision.group_id)));
            lines.push(format!("Accepted: {}", decision.accepted));
            lines.push(format!(
                "Decided at: {}",
                format_timestamp_local(decision.decided_at)
            ));
        }
        Some(discovery_packet::Body::GroupEvent(event)) => {
            lines.push("Type: group event".to_owned());
            lines.push(format!("Group ID: {}", compact_bytes(&event.group_id)));
            lines.push(format!("Event: {:?}", event.event_type));
            lines.push(format!(
                "Occurred at: {}",
                format_timestamp_local(event.occurred_at)
            ));
        }
        Some(discovery_packet::Body::Sealed(sealed)) => {
            lines.push("Type: sealed".to_owned());
            lines.push(format!(
                "Target: {}",
                compact_bytes(&sealed.target_signing_public_key)
            ));
            lines.push(format!("Ciphertext: {} B", sealed.ciphertext.len()));
        }
        None => lines.push("Type: none".to_owned()),
    }
    lines.join("\n")
}

fn application_protobuf_detail(content: &ApplicationContent, sequence: Option<u64>) -> String {
    let mut lines = vec![format!(
        "Sent at: {}",
        format_timestamp_local(content.sent_at)
    )];
    if let Some(sequence) = sequence {
        lines.push(format!("Sequence: {sequence}"));
    }
    let Some(command) = content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    else {
        lines.push("Command: none".to_owned());
        return lines.join("\n");
    };
    match command {
        Cmd::UpdatePli(update) => {
            lines.push("Command: PLI update".to_owned());
            if let Some(location) = update.location.as_ref() {
                lines.push(format!("Fix at: {}", format_timestamp_local(location.ts)));
                lines.push(format!(
                    "Location: {:.7}, {:.7}",
                    location.latitude_e7 as f64 / 10_000_000.0,
                    location.longitude_e7 as f64 / 10_000_000.0
                ));
                if !location.callsign.is_empty() {
                    lines.push(format!("Callsign: {}", location.callsign));
                }
            } else {
                lines.push("Location: unavailable".to_owned());
            }
        }
        Cmd::MoveFeature(move_feature) => {
            lines.push(format!("Command: move feature {}", move_feature.uid));
            lines.push(format!(
                "Location: {:.7}, {:.7}",
                move_feature.latitude_e7 as f64 / 10_000_000.0,
                move_feature.longitude_e7 as f64 / 10_000_000.0
            ));
        }
        Cmd::SendChatMessage(message) => {
            lines.push("Command: chat message".to_owned());
            if let Some(message) = message.message.as_ref() {
                lines.push(format!("Recipient: {}", message.recipient_uid));
                lines.push(format!("Text: {}", message.message));
            }
        }
        Cmd::SendPicture(picture) => {
            lines.push("Command: picture".to_owned());
            if let Some(picture) = picture.picture.as_ref() {
                if !picture.title.is_empty() {
                    lines.push(format!("Title: {}", picture.title));
                }
                lines.push(format!("Image: {}", compact_bytes(&picture.avif_data)));
            }
        }
        _ => lines.push(format!("Command: {}", application_message_type(content))),
    }
    lines.join("\n")
}

fn compact_bytes(bytes: &[u8]) -> String {
    let preview = bytes
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("<{} B · {}>", bytes.len(), preview)
}

fn application_message_type(content: &ApplicationContent) -> String {
    match content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    {
        Some(Cmd::AddFeature(add)) => format!(
            "app/{}/add",
            add.feature.as_ref().map_or("feature", compact_feature_kind)
        ),
        Some(Cmd::UpdateFeature(update)) => format!(
            "app/{}/update",
            update
                .feature
                .as_ref()
                .map_or("feature", compact_feature_kind)
        ),
        Some(Cmd::MoveFeature(_)) => "app/feature/move".to_owned(),
        Some(Cmd::RemoveFeatures(_)) => "app/feature/remove".to_owned(),
        Some(Cmd::UpdatePli(_)) => "app/pli/update".to_owned(),
        Some(Cmd::SendChatMessage(_)) => "app/chat/send".to_owned(),
        Some(Cmd::SendPicture(_)) => "app/picture/send".to_owned(),
        Some(Cmd::UpdateStream(_)) => "app/stream/update".to_owned(),
        Some(Cmd::PublishCameraSignal(_)) => "app/camera/signal".to_owned(),
        Some(Cmd::SetGroupMemberRole(_)) => "app/group/role".to_owned(),
        None => "app/unknown".to_owned(),
    }
}

fn compact_feature_kind(feature: &felrax_message::CompactFeature) -> &'static str {
    use crate::felrax_message::compact_feature::Geom;
    match feature.geom.as_ref() {
        Some(Geom::Dot(_)) => "marker",
        Some(Geom::Rectangle(_)) => "rectangle",
        Some(Geom::Circle(_)) => "circle",
        Some(Geom::Drawing(_)) => "drawing",
        Some(Geom::Text(_)) => "text",
        Some(Geom::Milsymbol(_)) => "milsymbol",
        Some(Geom::Milgraphic(_)) => "milgraphic",
        Some(Geom::PhosphorIcon(_)) => "phosphor-icon",
        Some(Geom::Image(_)) => "image",
        None => "feature",
    }
}

fn payload_bytes(envelope: &Envelope) -> usize {
    match envelope.body.as_ref() {
        Some(envelope::Body::Discovery(payload)) => payload.encoded_len(),
        Some(envelope::Body::StaticGroup(payload)) => payload.encoded_len(),
        Some(envelope::Body::Transport(payload)) => payload.encoded_len(),
        Some(envelope::Body::ReplayStatus(payload)) => payload.encoded_len(),
        Some(envelope::Body::Ack(payload)) => payload.encoded_len(),
        None => 0,
    }
}

fn remember_outbound_id(state: &mut MonitorState, id: Vec<u8>) {
    if state.outbound_ids.insert(id.clone()) {
        state.outbound_order.push_back(id);
    }
    while state.outbound_order.len() > OUTBOUND_ID_CAPACITY {
        if let Some(expired) = state.outbound_order.pop_front() {
            state.outbound_ids.remove(&expired);
            state.outbound_events.remove(&expired);
        }
    }
}

fn push_event(state: &mut MonitorState, event: NetworkEvent) -> Arc<NetworkEvent> {
    if state.events.len() >= EVENT_CAPACITY {
        if let Some(expired) = state.events.pop_front()
            && expired.direction == NetworkDirection::Outbound
            && state
                .outbound_events
                .get(expired.transport_uid.as_slice())
                .is_some_and(|indexed| indexed.sequence == expired.sequence)
        {
            state
                .outbound_events
                .remove(expired.transport_uid.as_slice());
        }
        state.totals.omitted_events = state.totals.omitted_events.saturating_add(1);
    }
    let event = Arc::new(event);
    state.events.push_back(event.clone());
    event
}

fn mark_latest_discarded(state: &mut MonitorState, reason: &str) -> bool {
    let Some(slot) = state.events.len().checked_sub(1) else {
        return false;
    };
    let mut event = (*state.events[slot]).clone();
    if matches!(event.status, NetworkEventStatus::Discarded { .. }) {
        return false;
    }
    event.status = NetworkEventStatus::Discarded {
        reason: reason.to_owned(),
    };
    event.protobuf_detail = format!("{}\n\nDiscarded: {reason}", event.protobuf_detail);
    state.totals.discarded_count = state.totals.discarded_count.saturating_add(1);
    state.totals.discarded_bytes = state
        .totals
        .discarded_bytes
        .saturating_add(event.envelope_bytes as u64);
    state.events[slot] = Arc::new(event);
    true
}

fn supersede_previous_discovery(state: &mut MonitorState) {
    let Some(current_slot) = state.events.len().checked_sub(1) else {
        return;
    };
    let Some(key) = state.events[current_slot].discovery_key.clone() else {
        return;
    };
    for slot in 0..current_slot {
        let previous = &state.events[slot];
        if previous.direction != NetworkDirection::Inbound
            || !matches!(
                previous.source,
                NetworkIngressSource::Cache
                    | NetworkIngressSource::History
                    | NetworkIngressSource::Snapshot
                    | NetworkIngressSource::Archive
                    | NetworkIngressSource::RouteHistory
                    | NetworkIngressSource::Stream
            )
            || previous.discovery_key.as_deref() != Some(key.as_str())
            || matches!(previous.status, NetworkEventStatus::Discarded { .. })
        {
            continue;
        }
        let mut event = (**previous).clone();
        event.status = NetworkEventStatus::Discarded {
            reason: "superseded-discovery".to_owned(),
        };
        event.protobuf_detail = format!(
            "{}\n\nDiscarded: superseded-discovery",
            event.protobuf_detail
        );
        state.totals.discarded_count = state.totals.discarded_count.saturating_add(1);
        state.totals.discarded_bytes = state
            .totals
            .discarded_bytes
            .saturating_add(event.envelope_bytes as u64);
        state.events[slot] = Arc::new(event);
    }
}

fn discovery_identity_key(envelope: &Envelope) -> Option<String> {
    let Some(envelope::Body::Discovery(payload)) = envelope.body.as_ref() else {
        return None;
    };
    let packet = DiscoveryPacket::decode(payload.packet.as_slice()).ok()?;
    match packet.body? {
        discovery_packet::Body::Announcement(value) => Some(format!(
            "announcement:{}",
            hex_bytes(&value.signing_public_key)
        )),
        discovery_packet::Body::Presence(value) => Some(format!(
            "presence:{}:{}",
            hex_bytes(&value.member_id),
            value
                .group_ids
                .iter()
                .map(|group_id| hex_bytes(group_id))
                .collect::<Vec<_>>()
                .join(",")
        )),
        discovery_packet::Body::Invite(value) => {
            Some(format!("invite:{}", hex_bytes(&value.invite_id)))
        }
        discovery_packet::Body::InviteDecision(value) => Some(format!(
            "invite-decision:{}:{}",
            hex_bytes(&value.invite_id),
            hex_bytes(&value.signing_public_key)
        )),
        discovery_packet::Body::GroupEvent(value) => Some(format!(
            "group-event:{}:{}:{}",
            hex_bytes(&value.group_id),
            value.event_type,
            hex_bytes(&value.sender_signing_public_key)
        )),
        discovery_packet::Body::Sealed(value) => Some(format!(
            "sealed:{}:{}",
            hex_bytes(&value.target_signing_public_key),
            hex_bytes(&value.packet_id)
        )),
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut value = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(value, "{byte:02x}");
    }
    value
}

fn next_sequence(state: &mut MonitorState) -> u64 {
    state.next_sequence = state.next_sequence.saturating_add(1);
    state.next_sequence
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::{
        ApplicationContent, DiscoveryPacket, EVENT_CAPACITY, Envelope, NetworkEventStatus,
        NetworkIngressSource, NetworkMonitor, UNSET, application_protobuf_detail, discovery_packet,
        message_metadata,
    };
    use crate::{
        envelope::EnvelopeBuilder,
        felrax_discovery::{GroupInvite, GroupPresence},
        felrax_message::{
            Command, DiscoveryPayload, Picture, SendPicture, StaticGroupPayload, UpdatePli,
            Version, command::Cmd, envelope::Body,
        },
        group::encode_group_id,
    };
    use prost::Message as _;

    #[test]
    fn monitor_is_bounded_but_totals_cover_all_events() {
        let monitor = NetworkMonitor::default();
        for index in 0..EVENT_CAPACITY + 10 {
            let mut envelope = EnvelopeBuilder::static_group(
                7,
                StaticGroupPayload {
                    ciphertext: vec![index as u8],
                    ..Default::default()
                },
            );
            envelope.transport_uid = index.to_be_bytes().to_vec();
            let size = envelope.encoded_len();
            monitor.record_inbound(&envelope, size, NetworkIngressSource::Stream);
        }

        let snapshot = monitor.snapshot();
        assert_eq!(snapshot.events.len(), EVENT_CAPACITY);
        assert_eq!(snapshot.totals.inbound_count, (EVENT_CAPACITY + 10) as u64);
        assert_eq!(snapshot.totals.omitted_events, 10);
    }

    #[test]
    fn stream_echo_of_known_outbound_message_is_marked_self_sent() {
        let monitor = NetworkMonitor::default();
        let envelope = EnvelopeBuilder::static_group(
            7,
            StaticGroupPayload {
                ciphertext: vec![1],
                ..Default::default()
            },
        );
        let size = envelope.encoded_len();
        monitor.record_outbound(
            &envelope,
            size,
            NetworkEventStatus::Delivered { transports: 1 },
        );
        monitor.record_inbound(&envelope, size, NetworkIngressSource::Stream);

        let snapshot = monitor.snapshot();
        assert!(snapshot.events.last().unwrap().self_sent);
    }

    #[test]
    fn decoded_application_annotation_exposes_specific_type_group_and_content() {
        let monitor = NetworkMonitor::default();
        let envelope = EnvelopeBuilder::static_group(
            7,
            StaticGroupPayload {
                ciphertext: vec![1, 2, 3],
                ..Default::default()
            },
        );
        monitor.record_outbound(
            &envelope,
            envelope.encoded_len(),
            NetworkEventStatus::Delivered { transports: 1 },
        );
        let content = ApplicationContent {
            sent_at: 10,
            command: Some(Command {
                cmd: Some(Cmd::UpdatePli(UpdatePli { location: None })),
            }),
        };
        monitor.annotate_application(&envelope.transport_uid, 7, &content, 11);
        monitor.record_inbound(
            &envelope,
            envelope.encoded_len(),
            NetworkIngressSource::Stream,
        );

        let snapshot = monitor.snapshot();
        let event = snapshot.events.last().unwrap();
        assert!(event.self_sent);
        assert_eq!(event.message_type, "app/pli/update");
        assert_eq!(event.group_id, Some(7));
        assert!(event.protobuf_detail.contains("Command: PLI update"));
        assert!(event.protobuf_detail.contains("Sequence: 11"));
    }

    #[test]
    fn discovery_presence_reports_its_group_and_uses_compact_details() {
        let group_id = 77;
        let second_group_id = 88;
        let packet = DiscoveryPacket {
            version: 1,
            body: Some(discovery_packet::Body::Presence(GroupPresence {
                group_ids: vec![encode_group_id(group_id), encode_group_id(second_group_id)],
                member_id: vec![0xbb; 8],
                ..Default::default()
            })),
        };
        let envelope = Envelope {
            version: Version::Version1.into(),
            transport_uid: vec![1; 8],
            group_id: encode_group_id(UNSET),
            body: Some(Body::Discovery(DiscoveryPayload {
                packet: packet.encode_to_vec(),
            })),
        };
        let metadata = message_metadata(&envelope);

        assert_eq!(metadata.message_type, "discovery/presence");
        assert_eq!(metadata.group_id, Some(group_id));
        assert_eq!(metadata.group_ids, vec![group_id, second_group_id]);
        assert!(
            metadata
                .protobuf_detail
                .contains("Member ID: <8 B · bbbbbbbb>")
        );
        assert!(metadata.protobuf_detail.contains("Type: presence"));
        assert!(!metadata.protobuf_detail.contains("187,\n"));
    }

    #[test]
    fn discovery_roster_sync_is_labeled_and_explains_snapshot_size() {
        let group_id = 77;
        let packet = DiscoveryPacket {
            version: 1,
            body: Some(discovery_packet::Body::Invite(GroupInvite {
                group_id: encode_group_id(group_id),
                group_name: "Alpha".to_owned(),
                roster_sync: true,
                full_roster: true,
                roster_revision: 9,
                ..Default::default()
            })),
        };
        let envelope = Envelope {
            version: Version::Version1.into(),
            transport_uid: vec![2; 8],
            group_id: encode_group_id(UNSET),
            body: Some(Body::Discovery(DiscoveryPayload {
                packet: packet.encode_to_vec(),
            })),
        };
        let metadata = message_metadata(&envelope);

        assert_eq!(metadata.message_type, "discovery/roster-sync");
        assert_eq!(metadata.group_id, Some(group_id));
        assert!(metadata.protobuf_detail.contains("Type: group roster sync"));
        assert!(metadata.protobuf_detail.contains("Mode: full snapshot"));
        assert!(metadata.protobuf_detail.contains("Roster revision: 9"));
    }

    #[test]
    fn picture_details_do_not_expand_binary_payloads() {
        let content = ApplicationContent {
            command: Some(Command {
                cmd: Some(Cmd::SendPicture(SendPicture {
                    picture: Some(Picture {
                        title: "full title remains visible".to_owned(),
                        avif_data: vec![0xab; 10_000],
                        ..Default::default()
                    }),
                })),
            }),
            ..Default::default()
        };
        let detail = application_protobuf_detail(&content, None);

        assert!(detail.contains("full title remains visible"));
        assert!(detail.contains("<10000 B · abababab>"));
        assert!(detail.len() < 2_000);
    }
}
