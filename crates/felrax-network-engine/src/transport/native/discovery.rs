use super::PRESENCE_GROUPS_PER_PACKET;
use crate::proto::discovery::{DiscoveryPacket, discovery_packet};
use crate::proto::message::{Envelope, FetchPage, envelope};
use prost::Message as _;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    time::{SystemTime, UNIX_EPOCH},
};
pub(super) fn history_replay(page: &FetchPage) -> impl Iterator<Item = Envelope> + '_ {
    page.items.iter().filter_map(|item| {
        item.envelope
            .clone()
            .filter(|envelope| match envelope.body.as_ref() {
                Some(envelope::Body::StaticGroup(_) | envelope::Body::Transport(_)) => true,
                Some(envelope::Body::Discovery(_)) => {
                    !discovery_snapshot_keys(envelope, unix_seconds()).is_empty()
                }
                _ => false,
            })
    })
}

pub(super) fn remember_replay(seen: &mut HashSet<Vec<u8>>, envelope: &Envelope) -> bool {
    if envelope.transport_uid.is_empty() {
        return true;
    }
    seen.insert(envelope.transport_uid.clone())
}

pub(super) fn is_discovery(envelope: &Envelope) -> bool {
    matches!(envelope.body.as_ref(), Some(envelope::Body::Discovery(_)))
}

pub(super) fn compact_discovery(envelopes: impl IntoIterator<Item = Envelope>) -> Vec<Envelope> {
    let mut snapshot = DiscoverySnapshot::default();
    for envelope in envelopes {
        snapshot.push(envelope);
    }
    snapshot.into_vec()
}

#[derive(Default)]
pub(super) struct DiscoverySnapshot {
    positions: HashMap<String, usize>,
    entries: Vec<DiscoverySnapshotEntry>,
}

struct DiscoverySnapshotEntry {
    envelope: Envelope,
    active_keys: usize,
}

impl FromIterator<Envelope> for DiscoverySnapshot {
    fn from_iter<T: IntoIterator<Item = Envelope>>(iter: T) -> Self {
        let mut snapshot = Self::default();
        for envelope in iter {
            snapshot.push(envelope);
        }
        snapshot
    }
}

impl DiscoverySnapshot {
    pub(super) fn from(envelopes: impl IntoIterator<Item = Envelope>) -> Self {
        envelopes.into_iter().collect()
    }

    pub(super) fn push(&mut self, envelope: Envelope) {
        let keys = discovery_snapshot_keys(&envelope, unix_seconds());
        if keys.is_empty() {
            return;
        }
        let index = self.entries.len();
        let mut active_keys = 0;
        for key in keys {
            if let Some(previous) = self.positions.insert(key, index) {
                self.entries[previous].active_keys =
                    self.entries[previous].active_keys.saturating_sub(1);
            }
            active_keys += 1;
        }
        self.entries.push(DiscoverySnapshotEntry {
            envelope,
            active_keys,
        });
    }

    pub(super) fn into_vec(self) -> Vec<Envelope> {
        self.entries
            .into_iter()
            .filter_map(|entry| (entry.active_keys != 0).then_some(entry.envelope))
            .collect()
    }
}

pub(super) fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn discovery_snapshot_keys(envelope: &Envelope, now: u64) -> Vec<String> {
    let Some(envelope::Body::Discovery(payload)) = envelope.body.as_ref() else {
        return Vec::new();
    };
    let Ok(packet) = DiscoveryPacket::decode(payload.packet.as_slice()) else {
        return Vec::new();
    };
    match packet.body {
        Some(discovery_packet::Body::Announcement(value)) if value.expires_at >= now => {
            vec![format!(
                "announcement:{}",
                binary_id(&value.signing_public_key)
            )]
        }
        Some(discovery_packet::Body::Presence(value))
            if value.expires_at >= now
                && !value.group_ids.is_empty()
                && value.group_ids.len() <= PRESENCE_GROUPS_PER_PACKET
                && value.group_ids.iter().all(|group_id| {
                    group_id.len() == 16 && group_id.iter().any(|byte| *byte != 0)
                })
                && value.group_ids.windows(2).all(|pair| pair[0] < pair[1]) =>
        {
            value
                .group_ids
                .iter()
                .map(|group_id| {
                    format!(
                        "presence:{}:{}",
                        binary_id(group_id),
                        binary_id(&value.member_id)
                    )
                })
                .collect()
        }
        Some(discovery_packet::Body::Invite(value))
            if value.invite_id.len() == 16 && value.expires_at >= now =>
        {
            vec![format!("invite:{}", binary_id(&value.invite_id))]
        }
        Some(discovery_packet::Body::InviteDecision(value)) if value.expires_at >= now => {
            vec![format!(
                "invite-decision:{}:{}",
                binary_id(&value.invite_id),
                binary_id(&value.signing_public_key)
            )]
        }
        Some(discovery_packet::Body::GroupEvent(value)) if value.expires_at >= now => {
            vec![format!(
                "group-event:{}:{}:{}",
                binary_id(&value.group_id),
                value.event_type,
                binary_id(&value.sender_signing_public_key)
            )]
        }
        Some(discovery_packet::Body::Sealed(value))
            if value.expires_at >= now && value.packet_id.len() == 16 =>
        {
            vec![format!(
                "sealed:{}{}:{}",
                binary_id(&value.target_signing_public_key),
                binary_id(&value.group_id),
                binary_id(&value.packet_id)
            )]
        }
        _ => Vec::new(),
    }
}

pub(super) fn binary_id(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(result, "{byte:02x}");
    }
    result
}
