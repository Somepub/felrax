use crate::{
    diagnostics::short_binary_id,
    envelope::ReplayGuard,
    felrax_message::{ApplicationContent, Envelope, envelope::Body},
    group::{self, MemberStatus, decode_group_id, display_group_id},
    network::{bus::NetworkBus, monitor::NetworkIngressSource},
    profile::ProfileStoreHandle,
    time::now_ts,
};
use std::sync::Arc;
use prost::Message as _;

use super::protocols::decode_plain_group_application;
use super::types::DecodedGroupApplication;

pub struct PlainGroupMessageProcessor {
    profile_store: ProfileStoreHandle,
    network: Arc<NetworkBus>,
    replay_guard: ReplayGuard,
}

impl PlainGroupMessageProcessor {
    pub fn new(profile_store: ProfileStoreHandle, network: Arc<NetworkBus>) -> Self {
        Self {
            profile_store,
            network,
            replay_guard: ReplayGuard::default(),
        }
    }

    pub fn process(
        &mut self,
        envelope: Envelope,
        source: NetworkIngressSource,
    ) -> Option<DecodedGroupApplication> {
        let group_id = decode_group_id(&envelope.group_id)?;
        let transport_size = envelope.encoded_len();
        let transaction = self.profile_store.edit_without_save(|profile| {
            let group = profile
                .groups
                .receive_group(group_id)
                .ok_or_else(|| anyhow::anyhow!("unknown or disabled group"))?;
            let group_name = group.name.clone();
            let sender_device_id = match envelope.body.as_ref() {
                Some(Body::StaticGroup(payload)) => payload.sender_device_id.clone(),
                Some(Body::Transport(payload)) => payload.sender_device_id.clone(),
                _ => anyhow::bail!("not a plain group payload"),
            };
            let member = group
                .members
                .get(&sender_device_id)
                .ok_or_else(|| anyhow::anyhow!("sender is not a known group member"))?;
            if member.status == MemberStatus::Revoked {
                anyhow::bail!("sender is revoked");
            }
            let plaintext = decode_plain_group_application(group_id, group, member, &envelope)?;
            let content = ApplicationContent::decode(plaintext.as_slice())?;
            let sender_public_key = member.signing_public_key;
            let seen_at = now_ts().seconds.max(0) as u64;
            let mut member_activated = false;
            if let Some(member) = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
                .and_then(|group| group.members.get_mut(&sender_device_id))
            {
                if member.status == MemberStatus::Pending {
                    if let Some(invite_id) = member.invite_id.take() {
                        group::discovery::complete_outbound_invite(&invite_id);
                    }
                    member.status = MemberStatus::Active;
                    member.revoked_at = None;
                    member_activated = true;
                }
                member.last_seen = Some(seen_at);
            }
            let self_sender = sender_device_id == profile.identity.device_id();
            anyhow::Ok((
                group_name,
                sender_device_id,
                sender_public_key,
                content,
                self_sender,
                member_activated,
            ))
        });
        let (
            group_name,
            sender_device_id,
            sender_public_key,
            content,
            self_sender,
            member_activated,
        ) = match transaction {
            Ok(value) => value,
            Err(error) => {
                self.network
                    .monitor()
                    .mark_discarded(&envelope.transport_uid, "plain-group-processing-failed");
                log::debug!(
                    "Dropping group application message={} group={} error={error}",
                    short_binary_id(&envelope.transport_uid),
                    display_group_id(group_id)
                );
                return None;
            }
        };
        if !self
            .replay_guard
            .accept(group_id, sender_public_key, content.sequence)
        {
            self.network
                .monitor()
                .mark_discarded(&envelope.transport_uid, "replayed-sequence");
            return None;
        }
        self.network.monitor().annotate_inbound_application(
            &envelope.transport_uid,
            &content,
            Some(group_id),
        );
        self.network
            .monitor()
            .annotate_application(&envelope.transport_uid, group_id, &content);
        self.profile_store.save();
        Some(DecodedGroupApplication {
            envelope,
            group_id,
            group_name,
            content,
            sender_device_id,
            sender_public_key,
            self_sender,
            member_activated,
            transport_size,
            source,
        })
    }
}
