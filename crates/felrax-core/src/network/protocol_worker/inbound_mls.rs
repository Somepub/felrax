use super::{
    DecodedGroupApplication, GroupMessageProcessor, GroupMessageWorkerResult, GroupWorkerMetrics,
    inbound::InboundOutcome,
};
use crate::{
    diagnostics::short_binary_id,
    felrax_message::{
        ApplicationContent, Envelope, GroupMemberRole, MlsPayload, command::Cmd, envelope::Body,
    },
    group::{
        GroupId, GroupMember, MemberRole, MemberStatus, MembershipError, display_group_id, mls,
    },
    network::monitor::NetworkIngressSource,
    time::now_ts,
};
use prost::Message as _;
use std::{collections::BTreeSet, sync::atomic::Ordering};

impl GroupMessageProcessor {
    pub(super) fn process_commit(
        &self,
        group_id: GroupId,
        payload: &MlsPayload,
        transport_uid: &[u8],
        source: NetworkIngressSource,
    ) -> Option<GroupMessageWorkerResult> {
        let result = self.profile_store.edit_without_save(|profile| {
            let Some(group) = profile.groups.receive_group(group_id) else {
                anyhow::bail!("unknown or disabled group");
            };
            let group_name = group.name.clone();
            let authorized_managers = group
                .members
                .values()
                .filter(|member| {
                    member.status == MemberStatus::Active && member.role.can_manage_members()
                })
                .map(|member| member.device_id.clone())
                .collect::<BTreeSet<_>>();
            let state = mls::apply_commit(
                &mut profile.identity,
                group_id,
                &payload.message,
                |device_id| authorized_managers.contains(device_id),
            )?;
            if let Some(group) = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
            {
                group.key_epoch = state.epoch;
                if state.removed {
                    group.enabled = false;
                    group.send = false;
                    group.receive = false;
                } else {
                    let roster = state.member_device_ids.iter().collect::<BTreeSet<_>>();
                    for member in group.members.values_mut() {
                        if member.status != MemberStatus::Revoked
                            && !roster.contains(&member.device_id)
                        {
                            member.status = MemberStatus::Revoked;
                            member.revoked_at = Some(now_ts().seconds.max(0) as u64);
                        }
                    }
                    for device_id in &state.member_device_ids {
                        if !group.members.contains_key(device_id) {
                            group.add_or_update_member(GroupMember {
                                device_id: device_id.clone(),
                                display_name: device_id.chars().take(10).collect(),
                                signing_public_key: [0; 32],
                                encryption_public_key: [0; 32],
                                role: MemberRole::Member,
                                status: MemberStatus::Pending,
                                joined_at: now_ts().seconds.max(0) as u64,
                                invite_id: None,
                                revoked_at: None,
                                last_seen: None,
                            });
                        }
                    }
                }
            }
            anyhow::Ok((group_name, state))
        });
        match result {
            Ok((group_name, state)) => {
                log::debug!(
                    "Applied MLS commit group=\"{}\" epoch={} removed={}",
                    group_name,
                    state.epoch,
                    state.removed
                );
                Some(GroupMessageWorkerResult::ProfileChanged)
            }
            Err(error) => {
                if source.is_history() {
                    self.network
                        .note_server_history_decrypt_failure(transport_uid);
                }
                self.network
                    .monitor()
                    .mark_discarded(transport_uid, "mls-commit-failed");
                log::warn!(
                    "Dropping invalid MLS commit group={}: {error}",
                    display_group_id(group_id)
                );
                None
            }
        }
    }

    pub(super) fn process_application(
        &mut self,
        envelope: Envelope,
        group_id: GroupId,
        transport_size: usize,
        source: NetworkIngressSource,
        metrics: &GroupWorkerMetrics,
    ) -> InboundOutcome {
        let message = match envelope.body.as_ref() {
            Some(Body::Mls(payload)) => payload.message.clone(),
            _ => return InboundOutcome::Complete(None),
        };
        let message_epoch = mls::message_epoch(&message).ok().flatten();
        let current_epoch = {
            let profile = self.profile_store.profile();
            let profile = profile.read();
            profile
                .groups
                .receive_group(group_id)
                .map(|group| group.key_epoch)
        };
        let transaction = self.profile_store.edit_without_save(|profile| {
            let group = profile
                .groups
                .receive_group(group_id)
                .ok_or_else(|| anyhow::anyhow!("unknown or disabled group"))?;
            let group_name = group.name.clone();
            let application = mls::process_application_message(
                &mut profile.identity,
                group_id,
                message.as_slice(),
            )?;
            let content = ApplicationContent::decode(application.plaintext.as_slice())?;
            let member = profile
                .groups
                .receive_group(group_id)
                .and_then(|group| group.members.get(&application.sender_device_id))
                .ok_or_else(|| anyhow::anyhow!("MLS sender is not a known group member"))?;
            if member.signing_public_key != application.sender_public_key
                || member.status == MemberStatus::Revoked
            {
                anyhow::bail!("MLS sender identity is not bound to the group member");
            }
            let mut member_activated = false;
            let seen_at = now_ts().seconds.max(0) as u64;
            if let Some(member) = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
                .and_then(|group| group.members.get_mut(&application.sender_device_id))
            {
                if member.status == MemberStatus::Pending {
                    if let Some(invite_id) = member.invite_id.take() {
                        self.discovery.complete_outbound_invite(&invite_id);
                    }
                    member.status = MemberStatus::Active;
                    member.revoked_at = None;
                    member_activated = true;
                }
                member.last_seen = Some(seen_at);
            }
            for group in profile.groups.entries.values_mut() {
                let Some(member) = group.members.get_mut(&application.sender_device_id) else {
                    continue;
                };
                if member.status == MemberStatus::Active
                    && member.signing_public_key == application.sender_public_key
                {
                    member.last_seen = Some(seen_at);
                }
            }
            let self_sender = profile
                .identity
                .owns_public_key(&application.sender_public_key);
            anyhow::Ok((
                group_name,
                application,
                content,
                self_sender,
                member_activated,
            ))
        });
        let (group_name, application, content, self_sender, member_activated) = match transaction {
            Ok(result) => result,
            Err(error) => {
                match error.downcast_ref::<mls_rs::error::MlsError>() {
                    Some(mls_rs::error::MlsError::CantProcessMessageFromSelf) => {
                        self.network
                            .monitor()
                            .mark_self_sent(&envelope.transport_uid);
                        if source.is_history() {
                            self.network
                                .note_server_history_filtered(&envelope.transport_uid, "self-echo");
                        }
                        self.network
                            .monitor()
                            .mark_discarded(&envelope.transport_uid, "self-echo");
                        log::trace!(
                            "Ignoring echoed local MLS application message={}",
                            short_binary_id(&envelope.transport_uid)
                        )
                    }
                    Some(mls_rs::error::MlsError::KeyMissing(generation)) => {
                        if source.is_history() {
                            self.network.note_server_history_filtered(
                                &envelope.transport_uid,
                                "history-already-processed",
                            );
                            self.network
                                .monitor()
                                .mark_replayed(&envelope.transport_uid);
                            log::trace!(
                                "Ignoring MLS application message={} group={} generation={generation}: this device already consumed it, so its ratchet key is gone (expected for replayed history)",
                                short_binary_id(&envelope.transport_uid),
                                display_group_id(group_id)
                            );
                        } else {
                            self.network
                                .monitor()
                                .mark_discarded(&envelope.transport_uid, "mls-key-unavailable");
                            log::warn!(
                                "Unable to process live MLS application message={} group={} generation={generation}: message key is unavailable",
                                short_binary_id(&envelope.transport_uid),
                                display_group_id(group_id)
                            );
                        }
                    }
                    Some(mls_rs::error::MlsError::InvalidFutureGeneration(_))
                    | Some(mls_rs::error::MlsError::InvalidEpoch) => {
                        if source.is_history()
                            && message_epoch.zip(current_epoch).is_some_and(
                                |(message_epoch, current_epoch)| message_epoch < current_epoch,
                            )
                        {
                            self.network.note_server_history_filtered(
                                &envelope.transport_uid,
                                "stale-mls-epoch",
                            );
                            self.network
                                .monitor()
                                .mark_discarded(&envelope.transport_uid, "stale-mls-epoch");
                            log::debug!(
                                "Skipping stale MLS history application message={} group={} message_epoch={:?} current_epoch={:?}",
                                short_binary_id(&envelope.transport_uid),
                                display_group_id(group_id),
                                message_epoch,
                                current_epoch
                            );
                            return InboundOutcome::Complete(None);
                        }
                        log::debug!(
                            "Holding MLS application message={} group={} until history/commit recovery (error={error})",
                            short_binary_id(&envelope.transport_uid),
                            display_group_id(group_id)
                        );
                        return InboundOutcome::Pending;
                    }
                    Some(mls_rs::error::MlsError::EpochNotFound)
                        if source.is_history()
                            && message_epoch.zip(current_epoch).is_some_and(
                                |(message_epoch, current_epoch)| message_epoch < current_epoch,
                            ) =>
                    {
                        self.network.note_server_history_filtered(
                            &envelope.transport_uid,
                            "pre-join-mls-epoch",
                        );
                        self.network
                            .monitor()
                            .mark_discarded(&envelope.transport_uid, "pre-join-mls-epoch");
                        log::debug!(
                            "Skipping pre-join MLS history application message={} group={} message_epoch={:?} current_epoch={:?}",
                            short_binary_id(&envelope.transport_uid),
                            display_group_id(group_id),
                            message_epoch,
                            current_epoch
                        );
                    }
                    _ => {
                        if source.is_history() {
                            self.network
                                .note_server_history_decrypt_failure(&envelope.transport_uid);
                        }
                        metrics.failed.fetch_add(1, Ordering::Relaxed);
                        self.network
                            .monitor()
                            .mark_discarded(&envelope.transport_uid, "mls-processing-failed");
                        log::warn!(
                            "Dropping MLS application message={} group={} error={error}",
                            short_binary_id(&envelope.transport_uid),
                            display_group_id(group_id)
                        );
                    }
                }
                return InboundOutcome::Complete(None);
            }
        };
        self.network.monitor().annotate_inbound_application(
            &envelope.transport_uid,
            &content,
            Some(group_id),
        );
        if !self
            .replay_guard
            .accept(group_id, application.sender_public_key, content.sequence)
        {
            if !source.is_history() {
                self.network
                    .monitor()
                    .mark_discarded(&envelope.transport_uid, "replayed-sequence");
                log::warn!(
                    "Dropping replayed MLS application message={} group=\"{}\" sequence={}",
                    short_binary_id(&envelope.transport_uid),
                    group_name,
                    content.sequence
                );
                return InboundOutcome::Complete(None);
            }
            log::trace!(
                "Accepting repeated MLS history sequence for route reconstruction group={} sequence={}",
                display_group_id(group_id),
                content.sequence
            );
        }
        self.network
            .monitor()
            .annotate_application(&envelope.transport_uid, group_id, &content);
        if let Some(Cmd::SetGroupMemberRole(command)) = content
            .command
            .as_ref()
            .and_then(|command| command.cmd.as_ref())
        {
            let role = match GroupMemberRole::try_from(command.role).ok() {
                Some(GroupMemberRole::GroupAdmin) => MemberRole::Admin,
                Some(GroupMemberRole::GroupObserver) => MemberRole::Observer,
                Some(GroupMemberRole::GroupMember) => MemberRole::Member,
                _ => {
                    log::warn!("Dropping invalid group member role update");
                    return InboundOutcome::Complete(None);
                }
            };
            let updated = self.profile_store.edit_without_save(|profile| {
                let group = profile
                    .groups
                    .entries
                    .values_mut()
                    .find(|group| group.id == group_id)
                    .ok_or(MembershipError::MemberNotFound)?;
                group.set_member_role(&application.sender_device_id, &command.device_id, role)
            });
            if let Err(error) = updated {
                log::warn!("Dropping unauthorized group member role update: {error}");
                return InboundOutcome::Complete(None);
            }
            return InboundOutcome::Complete(Some(GroupMessageWorkerResult::ProfileChanged));
        }
        InboundOutcome::Complete(Some(GroupMessageWorkerResult::Application(
            DecodedGroupApplication {
                envelope,
                group_id,
                group_name,
                content,
                sender_device_id: application.sender_device_id,
                sender_public_key: application.sender_public_key,
                self_sender,
                member_activated,
                transport_size,
                source,
            },
        )))
    }
}
