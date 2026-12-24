//! Presence handling for group discovery.

use super::{
    DEFAULT_PRESENCE_TTL_SECS, GroupId, Identity, PRESENCE_GROUPS_PER_PACKET, Signature,
    VerifyingKey, WireGroupPresence, active_service, discovery_packet, group,
};
use ed25519_dalek::Verifier as _;
use prost::Message as _;
pub(crate) fn group_presence_packets(
    identity: &Identity,
    group_ids: impl IntoIterator<Item = GroupId>,
    now: u64,
) -> Vec<WireGroupPresence> {
    let mut group_ids = group_ids.into_iter().collect::<Vec<_>>();
    group_ids.sort_unstable();
    group_ids.dedup();
    group_ids
        .chunks(PRESENCE_GROUPS_PER_PACKET)
        .map(|group_ids| {
            let mut presence = WireGroupPresence {
                group_ids: group_ids
                    .iter()
                    .map(|group_id| group_id.to_be_bytes().to_vec())
                    .collect(),
                member_id: member_fingerprint(&identity.signing_public_key()).to_vec(),
                observed_at: now,
                expires_at: now + DEFAULT_PRESENCE_TTL_SECS,
                display_name: identity.callsign.clone(),
                signature: Vec::new(),
            };
            presence.signature = identity
                .sign_bytes(&presence_signing_bytes(&presence))
                .to_vec();
            presence
        })
        .collect()
}

pub(crate) fn decode_presence_group_ids(presence: &WireGroupPresence) -> Option<Vec<GroupId>> {
    if presence.group_ids.is_empty() || presence.group_ids.len() > PRESENCE_GROUPS_PER_PACKET {
        return None;
    }
    let group_ids = presence
        .group_ids
        .iter()
        .map(|group_id| group::decode_group_id(group_id))
        .collect::<Option<Vec<_>>>()?;
    (group_ids.iter().all(|group_id| *group_id != group::UNSET)
        && group_ids.windows(2).all(|pair| pair[0] < pair[1]))
    .then_some(group_ids)
}

pub(crate) fn member_fingerprint(signing_public_key: &[u8; 32]) -> [u8; 8] {
    let mut prefix = [0u8; 8];
    let prefix_len = signing_public_key.len().min(prefix.len());
    prefix[..prefix_len].copy_from_slice(&signing_public_key[..prefix_len]);
    prefix
}

pub(crate) fn verify_group_presence(
    presence: &WireGroupPresence,
    signing_public_key: &[u8; 32],
) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(signing_public_key) else {
        return false;
    };
    let Ok(signature): Result<[u8; 64], _> = presence.signature.as_slice().try_into() else {
        return false;
    };
    key.verify(
        &presence_signing_bytes(presence),
        &Signature::from_bytes(&signature),
    )
    .is_ok()
}

pub(crate) fn presence_signing_bytes(presence: &WireGroupPresence) -> Vec<u8> {
    let mut unsigned = presence.clone();
    unsigned.signature.clear();
    unsigned.encode_to_vec()
}

pub(crate) fn observe_remote_announcement(discovery_id: &str, device_id: &str) {
    if let Some(service) = active_service() {
        service.observe_remote_announcement(discovery_id, device_id);
    }
}

pub(crate) fn publish_packet(body: discovery_packet::Body) -> bool {
    active_service().is_some_and(|service| service.publish_packet(body))
}
