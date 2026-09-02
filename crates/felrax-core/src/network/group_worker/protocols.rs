use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::{ApplicationContent, Envelope, TransportPayload, envelope::Body},
    group::{Group, GroupId, GroupMember, GroupProtocol, static_key},
    profile::Identity,
};
use prost::Message as _;

pub(super) trait PlainProtocolHandler {
    fn encode(
        &self,
        identity: &Identity,
        group_id: GroupId,
        static_key: Option<&[u8; 16]>,
        sequence: u64,
        content: &ApplicationContent,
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

impl PlainProtocolHandler for SharedKeyHandler {
    fn encode(
        &self,
        identity: &Identity,
        group_id: GroupId,
        static_key: Option<&[u8; 16]>,
        sequence: u64,
        content: &ApplicationContent,
    ) -> anyhow::Result<Envelope> {
        let key = static_key.ok_or_else(|| anyhow::anyhow!("static group key unavailable"))?;
        let payload = static_key::encrypt_signed(
            identity,
            key,
            group_id,
            sequence,
            &content.encode_to_vec(),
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
            .static_key()
            .ok_or_else(|| anyhow::anyhow!("static group key unavailable"))?;
        anyhow::ensure!(
            !payload.signature.is_empty()
                && static_key::verify_signature(group_id, payload, &member.signing_public_key),
            "invalid static group signature"
        );
        static_key::decrypt(key, group_id, payload)
    }
}

impl PlainProtocolHandler for TransportHandler {
    fn encode(
        &self,
        identity: &Identity,
        group_id: GroupId,
        _static_key: Option<&[u8; 16]>,
        sequence: u64,
        content: &ApplicationContent,
    ) -> anyhow::Result<Envelope> {
        Ok(EnvelopeBuilder::transport(
            group_id,
            TransportPayload {
                sender_device_id: identity.device_id().to_owned(),
                sequence,
                payload: content.encode_to_vec(),
                signature: Vec::new(),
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

pub(super) fn encode_plain_group_envelope(
    identity: &Identity,
    group_id: GroupId,
    protocol: GroupProtocol,
    static_key_bytes: Option<&[u8; 16]>,
    sequence: u64,
    content: &ApplicationContent,
) -> anyhow::Result<Envelope> {
    match protocol {
        GroupProtocol::StaticGroupKey => {
            SharedKeyHandler.encode(identity, group_id, static_key_bytes, sequence, content)
        }
        GroupProtocol::TransportOnly => {
            TransportHandler.encode(identity, group_id, static_key_bytes, sequence, content)
        }
        GroupProtocol::Mls => anyhow::bail!("MLS messages must use the MLS encryption path"),
    }
}

pub(super) fn decode_plain_group_application(
    group_id: GroupId,
    group: &Group,
    member: &GroupMember,
    envelope: &Envelope,
) -> anyhow::Result<Vec<u8>> {
    match envelope.body.as_ref() {
        Some(Body::StaticGroup(_)) => SharedKeyHandler.decode(group_id, group, member, envelope),
        Some(Body::Transport(_)) => TransportHandler.decode(group_id, group, member, envelope),
        _ => anyhow::bail!("not a plain group payload"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::group::Group;

    #[test]
    fn shared_key_messages_decode_independently() {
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
        let first_envelope = encode_plain_group_envelope(
            &identity,
            group.id,
            GroupProtocol::StaticGroupKey,
            group.static_key(),
            first.sequence,
            &first,
        )
        .unwrap();
        let second_envelope = encode_plain_group_envelope(
            &identity,
            group.id,
            GroupProtocol::StaticGroupKey,
            group.static_key(),
            second.sequence,
            &second,
        )
        .unwrap();
        assert_eq!(
            decode_plain_group_application(group.id, &group, member, &second_envelope).unwrap(),
            second.encode_to_vec()
        );
        assert_eq!(
            decode_plain_group_application(group.id, &group, member, &first_envelope).unwrap(),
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
        let envelope = encode_plain_group_envelope(
            &identity,
            group.id,
            GroupProtocol::TransportOnly,
            None,
            content.sequence,
            &content,
        )
        .unwrap();
        assert_eq!(
            decode_plain_group_application(group.id, &group, member, &envelope).unwrap(),
            content.encode_to_vec()
        );
        let shared_group =
            Group::new_with_protocol(9, "shared", &identity, GroupProtocol::StaticGroupKey);
        assert!(
            decode_plain_group_application(shared_group.id, &shared_group, member, &envelope)
                .is_err()
        );
    }
}
