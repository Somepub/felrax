//! Stateless non-MLS group-protocol codecs.
//!
//! MLS is intentionally not implemented here: MLS commits and application
//! messages need the ordered ratchet state in `group::protocol::mls`. The two
//! protocols—static group key and transport-only—can encode/decode each
//! envelope independently and therefore share this dispatch layer.

use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::{ApplicationContent, Envelope, TransportPayload, envelope::Body},
    group::{Group, GroupId, GroupMember, GroupProtocol, SharedGroupKey},
    network::bus::PublishPolicy,
    profile::Identity,
};
use prost::Message as _;
use sha2::{Digest, Sha256};

use super::inbound::InboundProtocol;

trait StatelessProtocolHandler {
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

struct SharedKeyHandler;

struct TransportHandler;

impl StatelessProtocolHandler for SharedKeyHandler {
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
            .coalesce_key
            .as_ref()
            .map(|(_, label)| key.state_key(group_id, label))
            .transpose()?;
        let payload = key.encrypt_signed_with_state(
            identity,
            group_id,
            sequence,
            &content.encode_to_vec(),
            state_key,
            policy.expires_at,
            policy.state_tombstone,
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
            payload.sender_device_id == member.device_id,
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

impl StatelessProtocolHandler for TransportHandler {
    fn encode(
        &self,
        identity: &Identity,
        group_id: GroupId,
        _shared_key: Option<&SharedGroupKey>,
        sequence: u64,
        content: &ApplicationContent,
        policy: &PublishPolicy,
    ) -> anyhow::Result<Envelope> {
        let state_key = policy.coalesce_key.as_ref().map(|(_, label)| {
            let mut hash = Sha256::new();
            hash.update(b"felrax-transport-state-key-v1");
            hash.update(group_id.to_be_bytes());
            hash.update(label);
            hash.finalize().to_vec()
        });
        Ok(EnvelopeBuilder::transport(
            group_id,
            TransportPayload {
                sender_device_id: identity.device_id().to_owned(),
                sequence,
                payload: content.encode_to_vec(),
                signature: Vec::new(),
                state_key: state_key.clone().unwrap_or_default(),
                state_version: u64::from(state_key.is_some()) * sequence,
                expires_at: policy.expires_at,
                state_tombstone: policy.state_tombstone,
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
            payload.sender_device_id == member.device_id,
            "sender identity mismatch"
        );
        Ok(payload.payload.clone())
    }
}

pub(super) fn encode_stateless_group_envelope(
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
            SharedKeyHandler.encode(identity, group_id, shared_key, sequence, content, policy)
        }
        GroupProtocol::TransportOnly => {
            TransportHandler.encode(identity, group_id, shared_key, sequence, content, policy)
        }
        GroupProtocol::Mls => anyhow::bail!("MLS messages must use the MLS encryption path"),
    }
}

pub(super) fn decode_stateless_group_application(
    group_id: GroupId,
    group: &Group,
    member: &GroupMember,
    envelope: &Envelope,
    protocol: InboundProtocol,
) -> anyhow::Result<Vec<u8>> {
    match protocol {
        InboundProtocol::StaticGroupKey => {
            SharedKeyHandler.decode(group_id, group, member, envelope)
        }
        InboundProtocol::TransportOnly => {
            TransportHandler.decode(group_id, group, member, envelope)
        }
        InboundProtocol::Mls(_) => anyhow::bail!("MLS payload sent to stateless decoder"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::group::Group;

    #[test]
    fn static_group_key_messages_decode_out_of_order() {
        let identity = Identity::generate();
        let group = Group::new_with_protocol(7, "shared", &identity, GroupProtocol::StaticGroupKey);
        let device_id = identity.device_id();
        let member = group.members.get(device_id).unwrap();
        let first = ApplicationContent {
            sent_at: 1,
            sequence: 1,
            command: None,
        };
        let second = ApplicationContent {
            sent_at: 2,
            sequence: 2,
            command: None,
        };
        let first_envelope = encode_stateless_group_envelope(
            &identity,
            group.id,
            GroupProtocol::StaticGroupKey,
            group.shared_key(),
            first.sequence,
            &first,
            &PublishPolicy::default(),
        )
        .unwrap();
        let second_envelope = encode_stateless_group_envelope(
            &identity,
            group.id,
            GroupProtocol::StaticGroupKey,
            group.shared_key(),
            second.sequence,
            &second,
            &PublishPolicy::default(),
        )
        .unwrap();
        assert_eq!(
            decode_stateless_group_application(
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
            decode_stateless_group_application(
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
    fn transport_messages_are_order_independent_and_protocol_checked() {
        let identity = Identity::generate();
        let group =
            Group::new_with_protocol(8, "transport", &identity, GroupProtocol::TransportOnly);
        let device_id = identity.device_id();
        let member = group.members.get(device_id).unwrap();
        let content = ApplicationContent {
            sent_at: 1,
            sequence: 9,
            command: None,
        };
        let envelope = encode_stateless_group_envelope(
            &identity,
            group.id,
            GroupProtocol::TransportOnly,
            None,
            content.sequence,
            &content,
            &PublishPolicy::default(),
        )
        .unwrap();
        assert_eq!(
            decode_stateless_group_application(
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
            decode_stateless_group_application(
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
