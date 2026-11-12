//! Client-declared routing filters for live delivery, history, and discovery targets.
//!
//! Group headers select traffic; they are not proof of membership. Static payload
//! signature checks prove possession of the declared sender key, not that an
//! independent server roster authorized that key for the declared group.

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use felrax_network_engine::proto::{
    discovery::{DiscoveryPacket, discovery_packet},
    message::{Envelope, StaticGroupPayload, envelope},
};
use prost::Message as _;
use std::collections::HashSet;

#[derive(Clone, Default)]
/// Routing selections parsed from client headers, not a server-issued group credential.
pub struct SubscriptionAccess {
    pub groups: HashSet<Vec<u8>>,
    pub device_signing_public_key: Vec<u8>,
}

impl SubscriptionAccess {
    pub fn from_client_filter(
        groups_header: Option<&str>,
        device_key_header: Option<&str>,
    ) -> Result<Self, String> {
        const MAX_GROUPS: usize = 128;
        let mut groups = HashSet::new();
        if let Some(encoded_groups) = groups_header.filter(|value| !value.is_empty()) {
            for encoded_group in encoded_groups.split(',') {
                if groups.len() >= MAX_GROUPS {
                    return Err("too many group filters".to_owned());
                }
                let group_id = decode_hex(encoded_group)
                    .filter(|group_id| group_id.len() == 16)
                    .ok_or_else(|| "invalid group filter".to_owned())?;
                groups.insert(group_id);
            }
        }

        let device_signing_public_key = match device_key_header.filter(|value| !value.is_empty()) {
            Some(encoded_key) => decode_hex(encoded_key)
                .filter(|key| key.len() == 32)
                .ok_or_else(|| "invalid device signing public key".to_owned())?,
            None => Vec::new(),
        };
        Ok(Self {
            groups,
            device_signing_public_key,
        })
    }

    /// Check envelope consistency with the client's declared groups and device key.
    ///
    /// Static payloads additionally verify a sender signature. Transport-only
    /// payloads have no equivalent signature check in this implementation.
    pub fn allows_outbound(&self, envelope: &Envelope) -> bool {
        if envelope.group_id.is_empty() {
            return true;
        }
        if !self.allows_group(&envelope.group_id) || self.device_signing_public_key.len() != 32 {
            return false;
        }
        let expected_sender = &self.device_signing_public_key[..16];
        match envelope.body.as_ref() {
            Some(envelope::Body::StaticGroup(payload)) => {
                payload.sender_device_id == expected_sender
                    && verify_static_payload_signature(
                        &envelope.group_id,
                        payload,
                        &self.device_signing_public_key,
                    )
            }
            Some(envelope::Body::Transport(payload)) => payload.sender_device_id == expected_sender,
            _ => false,
        }
    }

    pub fn allows(&self, envelope: &Envelope) -> bool {
        if !envelope.group_id.is_empty() {
            return self.allows_group(&envelope.group_id);
        }
        let Some(envelope::Body::Discovery(payload)) = envelope.body.as_ref() else {
            return false;
        };
        let Ok(packet) = DiscoveryPacket::decode(payload.packet.as_slice()) else {
            return false;
        };
        let Some(body) = packet.body.as_ref() else {
            return false;
        };
        match body {
            discovery_packet::Body::Announcement(_) => true,
            discovery_packet::Body::Presence(presence) => presence
                .group_ids
                .iter()
                .any(|group_id| self.allows_group(group_id)),
            discovery_packet::Body::Invite(invite) => {
                // An invite must reach its named recipient before that recipient
                // can add the group to its subscription filter.
                let targeted_to_device = self.device_signing_public_key.len() == 32
                    && !invite.target_signing_public_key.is_empty()
                    && invite.target_signing_public_key == self.device_signing_public_key;
                targeted_to_device || self.allows_group(&invite.group_id)
            }
            discovery_packet::Body::InviteDecision(decision) => {
                self.allows_group(&decision.group_id)
            }
            discovery_packet::Body::GroupEvent(event) => {
                if event.target_signing_public_key.is_empty() {
                    self.allows_group(&event.group_id)
                } else {
                    self.device_signing_public_key.len() == 32
                        && event.target_signing_public_key == self.device_signing_public_key
                }
            }
        }
    }

    pub fn filter_envelope(&self, envelope: Envelope) -> Option<Envelope> {
        if !self.allows(&envelope) {
            return None;
        }
        Some(envelope)
    }

    fn allows_group(&self, group_id: &[u8]) -> bool {
        self.groups.contains(group_id)
    }
}

fn verify_static_payload_signature(
    group_id: &[u8],
    payload: &StaticGroupPayload,
    public_key: &[u8],
) -> bool {
    let (Ok(group_id), Ok(public_key), Ok(signature)) = (
        <[u8; 16]>::try_from(group_id),
        <[u8; 32]>::try_from(public_key),
        <[u8; 64]>::try_from(payload.signature.as_slice()),
    ) else {
        return false;
    };
    let Ok(verifying_key) = VerifyingKey::from_bytes(&public_key) else {
        return false;
    };
    let mut unsigned = payload.clone();
    unsigned.signature.clear();
    if !unsigned.state_metadata_signed {
        unsigned.state_key.clear();
        unsigned.expires_at = 0;
        unsigned.state_tombstone = false;
        unsigned.retain_state_history = false;
    }
    let mut signing_bytes = Vec::with_capacity(16 + unsigned.encoded_len());
    signing_bytes.extend_from_slice(&group_id);
    signing_bytes.extend_from_slice(&unsigned.encode_to_vec());
    verifying_key
        .verify(&signing_bytes, &Signature::from_bytes(&signature))
        .is_ok()
}

fn decode_hex(value: &str) -> Option<Vec<u8>> {
    if !value.len().is_multiple_of(2) || !value.is_ascii() {
        return None;
    }
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).ok())
        .collect()
}
