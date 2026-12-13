use super::{
    EVENT_CAPACITY, MonitorState, NetworkDirection, NetworkEvent, NetworkEventStatus,
    NetworkIngressSource, OUTBOUND_ID_CAPACITY,
};
use crate::felrax_discovery::{DiscoveryPacket, discovery_packet};
use crate::felrax_message::{Envelope, envelope};
use prost::Message as _;
use std::sync::Arc;
use web_time::{SystemTime, UNIX_EPOCH};

pub(super) fn remember_outbound_id(state: &mut MonitorState, id: Vec<u8>) {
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

pub(super) fn push_event(state: &mut MonitorState, event: NetworkEvent) -> Arc<NetworkEvent> {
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

pub(super) fn mark_latest_discarded(state: &mut MonitorState, reason: &str) -> bool {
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

pub(super) fn supersede_previous_discovery(state: &mut MonitorState) {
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

pub(super) fn discovery_identity_key(envelope: &Envelope) -> Option<String> {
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

pub(super) fn next_sequence(state: &mut MonitorState) -> u64 {
    state.next_sequence = state.next_sequence.saturating_add(1);
    state.next_sequence
}

pub(super) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
