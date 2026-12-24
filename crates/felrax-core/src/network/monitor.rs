//! Monitor handling for the core network layer.

mod details;
mod state;
#[cfg(test)]
mod tests;

use crate::{
    felrax_message::{ApplicationContent, Envelope},
    group::{GroupId, display_group_id},
    map::RestoredMapObject,
    time::format_timestamp_local,
};
use details::{application_message_type, application_protobuf_detail, event_from_envelope};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use state::{
    mark_latest_discarded, next_sequence, now_millis, push_event, remember_outbound_id,
    supersede_previous_discovery,
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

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
