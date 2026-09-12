use crate::{
    diagnostics::short_binary_id,
    felrax_discovery::{DiscoveryPacket, discovery_packet},
    felrax_message::{ApplicationContent, Envelope, MlsMessageKind, command::Cmd, envelope},
    group::{GroupId, UNSET, decode_group_id, display_group_id},
};
use parking_lot::Mutex;
use prost::Message as _;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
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
    Cache,
    Control,
}

impl NetworkIngressSource {
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::History => "history",
            Self::Cache => "cache",
            Self::Control => "control",
        }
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
            && let Some(outbound) = state.events.iter().rev().find(|event| {
                event.direction == NetworkDirection::Outbound
                    && event.transport_uid == envelope.transport_uid
                    && event.message_type.starts_with("app/")
            })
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
        event.protobuf_detail = compact_protobuf_debug(content);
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
        if matches!(&event.status, NetworkEventStatus::Discarded { .. }) {
            return false;
        }
        let reason = reason.into();
        event.status = NetworkEventStatus::Discarded {
            reason: reason.clone(),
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
        push_event(&mut state, event);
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
                protobuf_detail: format!("Restored {objects} map object(s) from local cache"),
                transport_uid: Vec::new(),
            },
        );
    }

    pub fn annotate_application(
        &self,
        transport_uid: &[u8],
        group_id: GroupId,
        content: &ApplicationContent,
    ) {
        let mut state = self.inner.lock();
        let message_type = application_message_type(content);
        let decoded = application_protobuf_detail(content);
        for event in &mut state.events {
            if event.transport_uid != transport_uid {
                continue;
            }
            let event = Arc::make_mut(event);
            event.message_type.clone_from(&message_type);
            event.group_id = Some(group_id);
            event.group_ids = vec![group_id];
            let outer = event
                .protobuf_detail
                .split("\n\nDecoded ApplicationContent:\n")
                .next()
                .unwrap_or_default();
            event.protobuf_detail = format!("{outer}\n\nDecoded ApplicationContent:\n{decoded}");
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
            source: event.source.clone(),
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
        Some(envelope::Body::Mls(payload)) => match MlsMessageKind::try_from(payload.kind).ok() {
            Some(MlsMessageKind::MlsApplication) => "mls/application".to_owned(),
            Some(MlsMessageKind::MlsCommit) => "mls/commit".to_owned(),
            _ => "mls/unknown".to_owned(),
        },
        Some(envelope::Body::Discovery(payload)) => {
            DiscoveryPacket::decode(payload.packet.as_slice())
                .ok()
                .map_or_else(
                    || "discovery/unknown".to_owned(),
                    |packet| {
                        decoded_detail = Some(compact_protobuf_debug(&packet));
                        match packet.body.as_ref() {
                            Some(discovery_packet::Body::Announcement(_)) => {
                                "discovery/announcement"
                            }
                            Some(discovery_packet::Body::Invite(invite)) => {
                                group_id = decode_group_id(&invite.group_id);
                                group_ids = group_id.into_iter().collect();
                                "discovery/invite"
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
                            Some(discovery_packet::Body::KeyPackageRequest(request)) => {
                                group_id = decode_group_id(&request.group_id);
                                group_ids = group_id.into_iter().collect();
                                "discovery/key-request"
                            }
                            Some(discovery_packet::Body::KeyPackageResponse(_)) => {
                                "discovery/key-response"
                            }
                            Some(discovery_packet::Body::InviteDecision(decision)) => {
                                group_id = decode_group_id(&decision.group_id);
                                group_ids = group_id.into_iter().collect();
                                "discovery/invite-decision"
                            }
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
        .map(|decoded| format!("{outer}\n\nDecoded DiscoveryPacket:\n{decoded}"))
        .unwrap_or(outer);
    EventMetadata {
        message_type,
        group_id,
        group_ids,
        protobuf_detail,
    }
}

fn envelope_protobuf_detail(envelope: &Envelope) -> String {
    let group_id = compact_bytes(&envelope.group_id);
    let transport_uid = compact_bytes(&envelope.transport_uid);
    let body = match envelope.body.as_ref() {
        Some(envelope::Body::Mls(payload)) => format!(
            "MlsPayload {{\n    kind: {:?},\n    epoch: {},\n    message: {},\n  }}",
            MlsMessageKind::try_from(payload.kind).ok(),
            payload.epoch,
            compact_bytes(&payload.message)
        ),
        Some(envelope::Body::Discovery(payload)) => format!(
            "DiscoveryPayload {{\n    packet: {},\n  }}",
            compact_bytes(&payload.packet)
        ),
        Some(envelope::Body::StaticGroup(payload)) => compact_protobuf_debug(payload),
        Some(envelope::Body::Transport(payload)) => compact_protobuf_debug(payload),
        Some(envelope::Body::ReplayStatus(payload)) => compact_protobuf_debug(payload),
        Some(envelope::Body::Ack(payload)) => format!(
            "Ack {{\n    uid: {},\n    ok: {},\n  }}",
            compact_bytes(&payload.uid),
            payload.ok
        ),
        None => "None".to_owned(),
    };
    format!(
        "Envelope {{\n  version: {},\n  transport_uid: {},\n  group_id: {},\n  body: {},\n}}",
        envelope.version, transport_uid, group_id, body
    )
}

fn application_protobuf_detail(content: &ApplicationContent) -> String {
    let mut display = content.clone();
    let picture_bytes = display
        .command
        .as_mut()
        .and_then(|command| command.cmd.as_mut())
        .and_then(|command| match command {
            Cmd::SendPicture(picture) => picture.picture.as_mut(),
            _ => None,
        })
        .map(|picture| std::mem::take(&mut picture.avif_data));
    let mut detail = compact_protobuf_debug(&display);
    if let Some(bytes) = picture_bytes {
        detail = detail.replacen(
            "avif_data: []",
            &format!("avif_data: {}", compact_bytes(&bytes)),
            1,
        );
    }
    detail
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
        Some(Cmd::PublishWebrtcSignal(_)) => "app/webrtc/signal".to_owned(),
        Some(Cmd::SetGroupMemberRole(_)) => "app/group/role".to_owned(),
        None => "app/unknown".to_owned(),
    }
}

fn compact_feature_kind(feature: &crate::felrax_message::CompactFeature) -> &'static str {
    use crate::felrax_message::compact_feature::Geom;
    match feature.geom.as_ref() {
        Some(Geom::Dot(_)) => "marker",
        Some(Geom::Rectangle(_)) => "rectangle",
        Some(Geom::Circle(_)) => "circle",
        Some(Geom::Text(_)) => "text",
        Some(Geom::Milsymbol(_)) => "milsymbol",
        Some(Geom::Milgraphic(_)) => "milgraphic",
        Some(Geom::PhosphorIcon(_)) => "phosphor-icon",
        None => "feature",
    }
}

fn compact_protobuf_debug(value: &impl std::fmt::Debug) -> String {
    compact_numeric_byte_lists(&format!("{value:#?}"))
}

fn compact_numeric_byte_lists(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = String::with_capacity(value.len());
    let mut cursor = 0;
    let mut copied_until = 0;
    while cursor < bytes.len() {
        if bytes[cursor] != b'[' {
            cursor += 1;
            continue;
        }
        let Some(relative_end) = bytes[cursor + 1..].iter().position(|byte| *byte == b']') else {
            break;
        };
        let end = cursor + 1 + relative_end;
        let body = &value[cursor + 1..end];
        let parsed = body
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::parse::<u8>)
            .collect::<Result<Vec<_>, _>>();
        if let Ok(field) = parsed
            && !field.is_empty()
        {
            output.push_str(&value[copied_until..cursor]);
            let preview = field
                .iter()
                .take(4)
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            output.push_str(&format!("<{} B · {}>", field.len(), preview));
            copied_until = end + 1;
        }
        cursor = end + 1;
    }
    output.push_str(&value[copied_until..]);
    output
}

fn payload_bytes(envelope: &Envelope) -> usize {
    match envelope.body.as_ref() {
        Some(envelope::Body::Mls(payload)) => payload.encoded_len(),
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
        }
    }
}

fn push_event(state: &mut MonitorState, event: NetworkEvent) {
    if state.events.len() >= EVENT_CAPACITY {
        state.events.pop_front();
        state.totals.omitted_events = state.totals.omitted_events.saturating_add(1);
    }
    state.events.push_back(Arc::new(event));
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
    use super::*;
    use crate::{
        envelope::EnvelopeBuilder,
        felrax_discovery::GroupPresence,
        felrax_message::{
            Command, DiscoveryPayload, MlsMessageKind, Picture, SendPicture, UpdatePli, Version,
            command::Cmd, envelope::Body,
        },
        group::encode_group_id,
    };

    #[test]
    fn monitor_is_bounded_but_totals_cover_all_events() {
        let monitor = NetworkMonitor::default();
        for index in 0..EVENT_CAPACITY + 10 {
            let mut envelope =
                EnvelopeBuilder::mls(7, MlsMessageKind::MlsApplication, 1, vec![index as u8]);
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
        let envelope = EnvelopeBuilder::mls(7, MlsMessageKind::MlsApplication, 1, vec![1]);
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
        let envelope = EnvelopeBuilder::mls(7, MlsMessageKind::MlsApplication, 1, vec![1, 2, 3]);
        monitor.record_outbound(
            &envelope,
            envelope.encoded_len(),
            NetworkEventStatus::Delivered { transports: 1 },
        );
        let content = ApplicationContent {
            sent_at: 10,
            sequence: 11,
            command: Some(Command {
                cmd: Some(Cmd::UpdatePli(UpdatePli { location: None })),
            }),
        };
        monitor.annotate_application(&envelope.transport_uid, 7, &content);

        let snapshot = monitor.snapshot();
        let event = snapshot.events.last().unwrap();
        assert_eq!(event.message_type, "app/pli/update");
        assert_eq!(event.group_id, Some(7));
        assert!(event.protobuf_detail.contains("Decoded ApplicationContent"));
        assert!(event.protobuf_detail.contains("sequence: 11"));
    }

    #[test]
    fn discovery_presence_reports_its_group_and_compacts_byte_fields() {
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
                .contains("member_id: <8 B · bbbbbbbb>")
        );
        assert!(!metadata.protobuf_detail.contains("187,\n"));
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
        let detail = application_protobuf_detail(&content);

        assert!(detail.contains("full title remains visible"));
        assert!(detail.contains("<10000 B · abababab>"));
        assert!(detail.len() < 2_000);
    }
}
