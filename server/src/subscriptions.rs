//! Client-declared routing filters for live delivery, history, and discovery targets.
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

const DEVICE_AUTH_DOMAIN: &[u8] = b"felrax-device-auth-v1";
const MAX_DEVICE_AUTH_SECONDS: u64 = 30 * 24 * 60 * 60;
const GROUP_ACCESS_TOKEN_LEN: usize = 32;

pub struct ClientFilter {
    pub groups: Vec<(Vec<u8>, Vec<u8>)>,
    pub device_signing_public_key: Vec<u8>,
}

impl ClientFilter {
    pub fn parse(
        groups_header: Option<&str>,
        device_key_header: Option<&str>,
        device_auth_header: Option<&str>,
        now: u64,
    ) -> Result<Self, String> {
        const MAX_GROUPS: usize = 128;
        let mut groups = Vec::new();
        if let Some(encoded_groups) = groups_header.filter(|value| !value.is_empty()) {
            for encoded_group in encoded_groups.split(',') {
                if groups.len() >= MAX_GROUPS {
                    return Err("too many group filters".to_owned());
                }
                let (encoded_id, encoded_token) =
                    encoded_group.split_once(':').unwrap_or((encoded_group, ""));
                let group_id = decode_hex(encoded_id)
                    .filter(|group_id| group_id.len() == 16)
                    .ok_or_else(|| "invalid group filter".to_owned())?;
                let token = decode_hex(encoded_token)
                    .filter(|token| token.is_empty() || token.len() == GROUP_ACCESS_TOKEN_LEN)
                    .ok_or_else(|| "invalid group access token".to_owned())?;
                if !groups.iter().any(|(existing, _)| *existing == group_id) {
                    groups.push((group_id, token));
                }
            }
        }

        let device_signing_public_key = match device_key_header.filter(|value| !value.is_empty()) {
            Some(encoded_key) => {
                let key = decode_hex(encoded_key)
                    .filter(|key| key.len() == 32)
                    .ok_or_else(|| "invalid device signing public key".to_owned())?;
                if !device_auth_valid(&key, device_auth_header, now) {
                    return Err("device key ownership is not proven".to_owned());
                }
                key
            }
            None => Vec::new(),
        };
        Ok(Self {
            groups,
            device_signing_public_key,
        })
    }
}

fn device_auth_valid(device_key: &[u8], auth_header: Option<&str>, now: u64) -> bool {
    let Some(auth) = auth_header.and_then(decode_hex) else {
        return false;
    };
    let (Ok(device_key), Some((expires_at, signature))) =
        (<[u8; 32]>::try_from(device_key), auth.split_at_checked(8))
    else {
        return false;
    };
    let (Ok(expires_at), Ok(signature)) = (
        <[u8; 8]>::try_from(expires_at),
        <[u8; 64]>::try_from(signature),
    ) else {
        return false;
    };
    let expiry = u64::from_be_bytes(expires_at);
    if expiry <= now || expiry > now.saturating_add(MAX_DEVICE_AUTH_SECONDS) {
        return false;
    }
    let Ok(verifying_key) = VerifyingKey::from_bytes(&device_key) else {
        return false;
    };
    let message = [DEVICE_AUTH_DOMAIN, &device_key, &expires_at].concat();
    verifying_key
        .verify(&message, &Signature::from_bytes(&signature))
        .is_ok()
}

impl SubscriptionAccess {
    /// Check envelope consistency with the client's declared groups and device key. Static payloads
    /// additionally verify a sender signature. Transport-only payloads have no equivalent signature
    /// check in this implementation.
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
            discovery_packet::Body::Announcement(_) => self.device_signing_public_key.len() == 32,
            discovery_packet::Body::Presence(presence) => presence
                .group_ids
                .iter()
                .any(|group_id| self.allows_group(group_id)),
            discovery_packet::Body::Invite(_) => false,
            discovery_packet::Body::InviteDecision(decision) => {
                self.allows_group(&decision.group_id)
            }
            discovery_packet::Body::GroupEvent(event) => {
                event.target_signing_public_key.is_empty() && self.allows_group(&event.group_id)
            }
            discovery_packet::Body::Sealed(sealed) if sealed.group_id.is_empty() => {
                self.device_signing_public_key.len() == 32
                    && sealed.target_signing_public_key == self.device_signing_public_key
            }
            discovery_packet::Body::Sealed(sealed) => self.allows_group(&sealed.group_id),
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

#[cfg(test)]
mod tests {
    use super::{
        ClientFilter, DEVICE_AUTH_DOMAIN, DiscoveryPacket, Envelope, MAX_DEVICE_AUTH_SECONDS,
        SubscriptionAccess, discovery_packet, envelope,
    };
    use ed25519_dalek::{Signer, SigningKey};
    use prost::Message as _;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn auth(key: &SigningKey, claimed: &[u8; 32], expires_at: u64) -> String {
        let message = [
            DEVICE_AUTH_DOMAIN,
            claimed.as_slice(),
            &expires_at.to_be_bytes(),
        ]
        .concat();
        hex(&[
            expires_at.to_be_bytes().as_slice(),
            &key.sign(&message).to_bytes(),
        ]
        .concat())
    }

    #[test]
    fn a_device_key_is_accepted_with_a_valid_ownership_proof() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let public = key.verifying_key().to_bytes();
        let filter = ClientFilter::parse(
            None,
            Some(&hex(&public)),
            Some(&auth(&key, &public, 2_000)),
            1_000,
        )
        .unwrap();
        assert_eq!(filter.device_signing_public_key, public);
    }

    #[test]
    fn announcements_reach_only_clients_with_a_proven_device_key() {
        use felrax_network_engine::proto::{
            discovery::DeviceAnnouncement, message::DiscoveryPayload,
        };
        let envelope = Envelope {
            body: Some(envelope::Body::Discovery(DiscoveryPayload {
                packet: DiscoveryPacket {
                    version: 1,
                    body: Some(discovery_packet::Body::Announcement(
                        DeviceAnnouncement::default(),
                    )),
                }
                .encode_to_vec(),
            })),
            ..Envelope::default()
        };
        assert!(!SubscriptionAccess::default().allows(&envelope));
        assert!(
            SubscriptionAccess {
                device_signing_public_key: vec![7; 32],
                ..SubscriptionAccess::default()
            }
            .allows(&envelope)
        );
    }

    #[test]
    fn a_device_key_without_proof_is_rejected() {
        let public = SigningKey::from_bytes(&[7; 32]).verifying_key().to_bytes();
        assert!(ClientFilter::parse(None, Some(&hex(&public)), None, 1_000).is_err());
    }

    #[test]
    fn another_devices_key_cannot_be_claimed() {
        let attacker = SigningKey::from_bytes(&[9; 32]);
        let victim = SigningKey::from_bytes(&[7; 32]).verifying_key().to_bytes();
        assert!(
            ClientFilter::parse(
                None,
                Some(&hex(&victim)),
                Some(&auth(&attacker, &victim, 2_000)),
                1_000,
            )
            .is_err()
        );
    }

    #[test]
    fn an_expired_or_far_future_proof_is_rejected() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let public = key.verifying_key().to_bytes();
        for expires_at in [1_000, 1_000 + MAX_DEVICE_AUTH_SECONDS + 1] {
            assert!(
                ClientFilter::parse(
                    None,
                    Some(&hex(&public)),
                    Some(&auth(&key, &public, expires_at)),
                    1_000,
                )
                .is_err()
            );
        }
    }

    #[test]
    fn group_claims_carry_their_access_tokens() {
        let header = format!("{}:{},{}", hex(&[1; 16]), hex(&[2; 32]), hex(&[3; 16]));
        let filter = ClientFilter::parse(Some(&header), None, None, 1_000).unwrap();
        assert_eq!(
            filter.groups,
            vec![(vec![1; 16], vec![2; 32]), (vec![3; 16], Vec::new())]
        );
    }
}
