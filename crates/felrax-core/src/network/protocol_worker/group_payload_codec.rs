//! Encode and decode static-key and transport-only group payloads.
//! Static-key decoding verifies the roster member's signature before decryption.
//! Transport-only payloads use plaintext and rely on the host transport for sender trust.

use super::inbound::InboundProtocol;
use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::{ApplicationContent, Envelope, TransportPayload, envelope::Body},
    group::{
        Group, GroupId, GroupMember, GroupProtocol, STATE_KEY_LEN, SharedGroupKey, StateMetadata,
    },
    network::bus::PublishPolicy,
    profile::{Identity, wire_device_id_from_public_key},
};
use prost::Message as _;
use sha2::{Digest, Sha256};

trait GroupPayloadCodec {
    fn encode(
        &self,
        identity: &Identity,
        group_id: GroupId,
        shared_key: Option<&SharedGroupKey>,
        sequence: u64,
        content: &ApplicationContent,
        policy: &PublishPolicy,
    ) -> anyhow::Result<Envelope>;

    fn decode(
        &self,
        group_id: GroupId,
        group: &Group,
        member: &GroupMember,
        envelope: &Envelope,
    ) -> anyhow::Result<Vec<u8>>;
}

struct SharedKeyCodec;

struct TransportOnlyCodec;

impl GroupPayloadCodec for SharedKeyCodec {
    fn encode(
        &self,
        identity: &Identity,
        group_id: GroupId,
        shared_key: Option<&SharedGroupKey>,
        sequence: u64,
        content: &ApplicationContent,
        policy: &PublishPolicy,
    ) -> anyhow::Result<Envelope> {
        let key = shared_key.ok_or_else(|| anyhow::anyhow!("static group key unavailable"))?;
        let state_key = policy
            .persist_state
            .then_some(policy.coalesce_key.as_ref())
            .flatten()
            .map(|(_, label)| key.state_key(group_id, label))
            .transpose()?;
        let payload = key.encrypt_signed_with_state(
            identity,
            group_id,
            sequence,
            &content.encode_to_vec(),
            StateMetadata {
                state_key,
                expires_at: policy.expires_at,
                state_tombstone: policy.state_tombstone,
                retain_state_history: policy.retain_state_history,
            },
        )?;
        Ok(EnvelopeBuilder::static_group(group_id, payload))
    }

    fn decode(
        &self,
        group_id: GroupId,
        group: &Group,
        member: &GroupMember,
        envelope: &Envelope,
    ) -> anyhow::Result<Vec<u8>> {
        let Some(Body::StaticGroup(payload)) = envelope.body.as_ref() else {
            anyhow::bail!("not a shared-key payload");
        };
        anyhow::ensure!(
            group.protocol == GroupProtocol::StaticGroupKey,
            "group protocol mismatch"
        );
        anyhow::ensure!(
            payload.sender_device_id == wire_device_id_from_public_key(&member.signing_public_key),
            "sender identity mismatch"
        );
        let key = group
            .shared_key()
            .ok_or_else(|| anyhow::anyhow!("static group key unavailable"))?;
        anyhow::ensure!(
            !payload.signature.is_empty()
                && SharedGroupKey::verify_signature(group_id, payload, &member.signing_public_key),
            "invalid static group signature"
        );
        key.decrypt(group_id, payload)
    }
}

impl GroupPayloadCodec for TransportOnlyCodec {
    fn encode(
        &self,
        identity: &Identity,
        group_id: GroupId,
        _shared_key: Option<&SharedGroupKey>,
        sequence: u64,
        content: &ApplicationContent,
        policy: &PublishPolicy,
    ) -> anyhow::Result<Envelope> {
        let state_key = policy
            .persist_state
            .then_some(policy.coalesce_key.as_ref())
            .flatten()
            .map(|(_, label)| {
                let mut hash = Sha256::new();
                hash.update(b"felrax-transport-state-key-v1");
                hash.update(group_id.to_be_bytes());
                hash.update(label);
                hash.finalize()[..STATE_KEY_LEN].to_vec()
            });
        let sender_device_id = wire_device_id_from_public_key(&identity.signing_public_key());
        // This mode intentionally delegates confidentiality and sender trust to
        // the transport. A roster ID match below is not a cryptographic signature.
        Ok(EnvelopeBuilder::transport(
            group_id,
            TransportPayload {
                sender_device_id,
                sequence,
                payload: content.encode_to_vec(),
                signature: Vec::new(),
                state_key: state_key.clone().unwrap_or_default(),
                expires_at: policy.expires_at,
                state_tombstone: policy.state_tombstone,
                retain_state_history: policy.retain_state_history,
            },
        ))
    }

    fn decode(
        &self,
        _group_id: GroupId,
        group: &Group,
        member: &GroupMember,
        envelope: &Envelope,
    ) -> anyhow::Result<Vec<u8>> {
        let Some(Body::Transport(payload)) = envelope.body.as_ref() else {
            anyhow::bail!("not a transport payload");
        };
        anyhow::ensure!(
            group.protocol == GroupProtocol::TransportOnly,
            "group protocol mismatch"
        );
        anyhow::ensure!(
            payload.sender_device_id == wire_device_id_from_public_key(&member.signing_public_key),
            "sender identity mismatch"
        );
        Ok(payload.payload.clone())
    }
}

pub(super) fn encode_group_envelope(
    identity: &Identity,
    group_id: GroupId,
    protocol: GroupProtocol,
    shared_key: Option<&SharedGroupKey>,
    sequence: u64,
    content: &ApplicationContent,
    policy: &PublishPolicy,
) -> anyhow::Result<Envelope> {
    anyhow::ensure!(protocol.is_available(), "group protocol is not compiled in");
    match protocol {
        GroupProtocol::StaticGroupKey => {
            SharedKeyCodec.encode(identity, group_id, shared_key, sequence, content, policy)
        }
        GroupProtocol::TransportOnly => {
            TransportOnlyCodec.encode(identity, group_id, shared_key, sequence, content, policy)
        }
    }
}

pub(super) fn decode_group_application(
    group_id: GroupId,
    group: &Group,
    member: &GroupMember,
    envelope: &Envelope,
    protocol: InboundProtocol,
) -> anyhow::Result<Vec<u8>> {
    match protocol {
        InboundProtocol::StaticGroupKey => SharedKeyCodec.decode(group_id, group, member, envelope),
        InboundProtocol::TransportOnly => {
            TransportOnlyCodec.decode(group_id, group, member, envelope)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ApplicationContent, GroupProtocol, Identity, InboundProtocol, PublishPolicy,
        decode_group_application, encode_group_envelope,
    };
    use crate::group::Group;
    use prost::Message as _;

    #[test]
    fn static_group_key_messages_decode_out_of_order() {
        let identity = Identity::generate();
        let group = Group::new_with_protocol(7, "shared", &identity, GroupProtocol::StaticGroupKey);
        let device_id = identity.device_id();
        let member = group.members.get(device_id).unwrap();
        let first = ApplicationContent {
            sent_at: 1,
            command: None,
        };
        let second = ApplicationContent {
            sent_at: 2,
            command: None,
        };
        let first_envelope = encode_group_envelope(
            &identity,
            group.id,
            GroupProtocol::StaticGroupKey,
            group.shared_key(),
            1,
            &first,
            &PublishPolicy::default(),
        )
        .unwrap();
        let second_envelope = encode_group_envelope(
            &identity,
            group.id,
            GroupProtocol::StaticGroupKey,
            group.shared_key(),
            2,
            &second,
            &PublishPolicy::default(),
        )
        .unwrap();
        assert_eq!(
            decode_group_application(
                group.id,
                &group,
                member,
                &second_envelope,
                InboundProtocol::StaticGroupKey,
            )
            .unwrap(),
            second.encode_to_vec()
        );
        assert_eq!(
            decode_group_application(
                group.id,
                &group,
                member,
                &first_envelope,
                InboundProtocol::StaticGroupKey,
            )
            .unwrap(),
            first.encode_to_vec()
        );
    }

    #[test]
    #[cfg(feature = "transport-only")]
    fn transport_accepts_reordered_messages_and_checks_protocol() {
        let identity = Identity::generate();
        let group =
            Group::new_with_protocol(8, "transport", &identity, GroupProtocol::TransportOnly);
        let device_id = identity.device_id();
        let member = group.members.get(device_id).unwrap();
        let content = ApplicationContent {
            sent_at: 1,
            command: None,
        };
        let envelope = encode_group_envelope(
            &identity,
            group.id,
            GroupProtocol::TransportOnly,
            None,
            9,
            &content,
            &PublishPolicy::default(),
        )
        .unwrap();
        assert_eq!(
            decode_group_application(
                group.id,
                &group,
                member,
                &envelope,
                InboundProtocol::TransportOnly,
            )
            .unwrap(),
            content.encode_to_vec()
        );
        let shared_group =
            Group::new_with_protocol(9, "shared", &identity, GroupProtocol::StaticGroupKey);
        assert!(
            decode_group_application(
                shared_group.id,
                &shared_group,
                member,
                &envelope,
                InboundProtocol::TransportOnly,
            )
            .is_err()
        );
    }
}
