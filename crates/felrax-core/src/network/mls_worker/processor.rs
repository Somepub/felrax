use super::{
    MlsWorkerJob, MlsWorkerMetrics, RuntimeWaker,
    types::{DecodedMlsApplication, MlsWorkerResult, OutboundMlsMessage, OutboundObjectUpdate},
};
use crate::{
    diagnostics::short_binary_id,
    envelope::{EnvelopeBuilder, ReplayGuard},
    felrax_message::{
        ApplicationContent, Envelope, GroupMemberRole, MlsMessageKind, MlsPayload, command::Cmd,
        envelope::Body,
    },
    group::{
        self, GroupId, GroupMember, MemberRole, MemberStatus, MembershipError, decode_group_id,
        display_group_id, mls,
    },
    network::bus::{NetworkBus, PublishUpdateKind},
    profile::ProfileStoreHandle,
    time::now_ts,
};
use crossbeam_channel::Sender;
use prost::Message as _;
use std::{
    collections::BTreeSet,
    sync::{Arc, atomic::Ordering},
};
use web_time::Instant;

pub(super) struct MlsProcessor {
    profile_store: ProfileStoreHandle,
    network: Arc<NetworkBus>,
    replay_guard: ReplayGuard,
}

impl MlsProcessor {
    pub(super) fn new(profile_store: ProfileStoreHandle, network: Arc<NetworkBus>) -> Self {
        Self {
            profile_store,
            network,
            replay_guard: ReplayGuard::default(),
        }
    }

    pub(super) fn process(
        &mut self,
        job: MlsWorkerJob,
        results: &Sender<MlsWorkerResult>,
        runtime_waker: &RuntimeWaker,
        metrics: &MlsWorkerMetrics,
    ) {
        match job {
            MlsWorkerJob::Inbound(envelope) => {
                if let Some(result) = self.process_inbound(envelope, metrics) {
                    if results.send(result).is_ok() {
                        wake(runtime_waker);
                    }
                }
            }
            MlsWorkerJob::Outbound(messages) => {
                self.process_outbound(messages, metrics, results, runtime_waker)
            }
            MlsWorkerJob::Barrier(done) => {
                let _ = done.send(());
            }
            MlsWorkerJob::Stop(done) => {
                self.profile_store.save();
                let _ = done.send(());
            }
        }
    }

    fn process_inbound(
        &mut self,
        envelope: Envelope,
        metrics: &MlsWorkerMetrics,
    ) -> Option<MlsWorkerResult> {
        let transport_size = envelope.encoded_len();
        let Some(Body::Mls(payload)) = envelope.body.as_ref() else {
            return None;
        };
        let group_id = decode_group_id(&envelope.group_id)
            .or_else(|| mls::message_group_id(&payload.message).ok())?;
        if group_id == group::UNSET {
            return None;
        }
        let kind = MlsMessageKind::try_from(payload.kind).unwrap_or(MlsMessageKind::Unspecified);
        match kind {
            MlsMessageKind::MlsWelcome => self.process_welcome(group_id, payload),
            MlsMessageKind::MlsCommit => self.process_commit(group_id, payload),
            MlsMessageKind::MlsApplication => {
                self.process_application(envelope, group_id, transport_size, metrics)
            }
            _ => None,
        }
    }

    fn process_welcome(&self, group_id: GroupId, payload: &MlsPayload) -> Option<MlsWorkerResult> {
        let local_device_id = self
            .profile_store
            .profile()
            .read()
            .identity
            .device_id()
            .to_owned();
        if payload.target_device_id != local_device_id {
            return None;
        }
        let metadata = payload.welcome_metadata.as_ref()?;
        let joined = self.profile_store.edit(|profile| -> anyhow::Result<()> {
            let state = mls::join_group(&mut profile.identity, &payload.message)?;
            if state.group_id != group_id {
                anyhow::bail!("MLS Welcome Group ID mismatch");
            }
            let id = profile
                .groups
                .add_with_id(group_id, metadata.name.clone(), &profile.identity);
            let joined = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == id)
                .ok_or_else(|| anyhow::anyhow!("joined group was not created"))?;
            joined.key_epoch = state.epoch;
            joined.owner_device_id.clone_from(&metadata.owner_device_id);
            joined.members.clear();
            for member in &metadata.members {
                let signing_public_key = member
                    .signing_public_key
                    .as_slice()
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("invalid signing key in Welcome metadata"))?;
                let encryption_public_key = member
                    .encryption_public_key
                    .as_slice()
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("invalid encryption key in Welcome metadata"))?;
                let role = match GroupMemberRole::try_from(member.role).ok() {
                    Some(GroupMemberRole::GroupOwner) => MemberRole::Owner,
                    Some(GroupMemberRole::GroupAdmin) => MemberRole::Admin,
                    Some(GroupMemberRole::GroupObserver) => MemberRole::Observer,
                    _ => MemberRole::Member,
                };
                joined.add_or_update_member(GroupMember {
                    device_id: member.device_id.clone(),
                    display_name: member.display_name.clone(),
                    signing_public_key,
                    encryption_public_key,
                    role,
                    status: MemberStatus::Active,
                    joined_at: member.joined_at,
                    invite_id: None,
                    revoked_at: None,
                    last_seen: None,
                });
            }
            Ok(())
        });
        match joined {
            Ok(()) => Some(MlsWorkerResult::ProfileChanged),
            Err(error) => {
                log::warn!("Dropping invalid MLS Welcome: {error}");
                None
            }
        }
    }

    fn process_commit(&self, group_id: GroupId, payload: &MlsPayload) -> Option<MlsWorkerResult> {
        let result = self.profile_store.edit(|profile| {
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
                Some(MlsWorkerResult::ProfileChanged)
            }
            Err(error) => {
                log::warn!(
                    "Dropping invalid MLS commit group={}: {error}",
                    display_group_id(group_id)
                );
                None
            }
        }
    }

    fn process_application(
        &mut self,
        envelope: Envelope,
        group_id: GroupId,
        transport_size: usize,
        metrics: &MlsWorkerMetrics,
    ) -> Option<MlsWorkerResult> {
        let transaction = self.profile_store.edit(|profile| {
            let group = profile
                .groups
                .receive_group(group_id)
                .ok_or_else(|| anyhow::anyhow!("unknown or disabled group"))?;
            let group_name = group.name.clone();
            let application = mls::process_application_message(
                &mut profile.identity,
                group_id,
                match envelope.body.as_ref() {
                    Some(Body::Mls(payload)) => payload.message.as_slice(),
                    _ => unreachable!(),
                },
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
                        group::discovery::complete_outbound_invite(&invite_id);
                    }
                    member.status = MemberStatus::Active;
                    member.revoked_at = None;
                    member_activated = true;
                }
                member.last_seen = Some(seen_at);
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
                if matches!(
                    error.downcast_ref::<mls_rs::error::MlsError>(),
                    Some(mls_rs::error::MlsError::CantProcessMessageFromSelf)
                ) {
                    log::debug!(
                        "Ignoring echoed local MLS application message={}",
                        short_binary_id(&envelope.transport_uid)
                    );
                } else {
                    metrics.failed.fetch_add(1, Ordering::Relaxed);
                    log::warn!(
                        "Dropping MLS application message={} group={} error={error}",
                        short_binary_id(&envelope.transport_uid),
                        display_group_id(group_id)
                    );
                }
                return None;
            }
        };
        if !self
            .replay_guard
            .accept(group_id, application.sender_public_key, content.sequence)
        {
            log::warn!(
                "Dropping replayed MLS application message={} group=\"{}\" sequence={}",
                short_binary_id(&envelope.transport_uid),
                group_name,
                content.sequence
            );
            return None;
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
                    return None;
                }
            };
            let updated = self.profile_store.edit(|profile| {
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
                return None;
            }
            return Some(MlsWorkerResult::ProfileChanged);
        }
        Some(MlsWorkerResult::Application(DecodedMlsApplication {
            envelope,
            group_id,
            group_name,
            content,
            sender_device_id: application.sender_device_id,
            sender_public_key: application.sender_public_key,
            self_sender,
            member_activated,
            transport_size,
        }))
    }

    fn process_outbound(
        &self,
        mut messages: Vec<OutboundMlsMessage>,
        metrics: &MlsWorkerMetrics,
        results: &Sender<MlsWorkerResult>,
        runtime_waker: &RuntimeWaker,
    ) {
        let started = Instant::now();
        let mut completed = Vec::new();
        for message in &mut messages {
            message.content.sequence = self.profile_store.next_sequence();
        }
        let encrypted = self.profile_store.edit(|profile| {
            messages
                .iter()
                .map(|message| {
                    let plaintext = message.content.encode_to_vec();
                    mls::encrypt_application_message(
                        &mut profile.identity,
                        message.group_id,
                        &plaintext,
                    )
                })
                .collect::<Vec<_>>()
        });
        for (message, encrypted) in messages.into_iter().zip(encrypted) {
            match encrypted {
                Ok(ciphertext) => {
                    let envelope = EnvelopeBuilder::mls(
                        message.group_id,
                        MlsMessageKind::MlsApplication,
                        message.epoch,
                        ciphertext,
                    );
                    let envelope_bytes = envelope.encoded_len();
                    let transport_uid = envelope.transport_uid.clone();
                    log::debug!(
                        "APP TX {} group=\"{}\" message={} sequence={} payload={}B env={}B",
                        message.summary,
                        message.group_name,
                        short_binary_id(&envelope.transport_uid),
                        message.content.sequence,
                        message.content.encoded_len(),
                        envelope_bytes
                    );
                    let tracking = message
                        .publication
                        .map(|publication| (publication, message.group_id));
                    self.network
                        .send_envelope_with_policy(envelope, tracking, message.policy);
                    self.network.monitor().annotate_application(
                        &transport_uid,
                        message.group_id,
                        &message.content,
                    );
                    if let Some(object_id) = message.object_id {
                        completed.push(OutboundObjectUpdate {
                            object_id,
                            group_id: message.group_id,
                            envelope_bytes,
                        });
                    }
                }
                Err(error) => {
                    metrics.failed.fetch_add(1, Ordering::Relaxed);
                    log::error!(
                        "Failed to encrypt outbound MLS message group=\"{}\": {error}",
                        message.group_name
                    );
                    if let Some(publication) = message.publication {
                        publication.update(
                            message.group_id,
                            PublishUpdateKind::Failed {
                                reason: format!("MLS encryption failed: {error}"),
                            },
                        );
                    }
                }
            }
        }
        if !completed.is_empty()
            && results
                .send(MlsWorkerResult::OutboundCompleted(completed))
                .is_ok()
        {
            wake(runtime_waker);
        }
        let elapsed = started.elapsed();
        if elapsed.as_millis() >= 16 {
            log::debug!(
                "MLS worker outbound batch crypto+persist={}ms",
                elapsed.as_millis()
            );
        }
    }
}

fn wake(runtime_waker: &RuntimeWaker) {
    if let Some(wake_tx) = runtime_waker.read().as_ref() {
        let _ = wake_tx.try_send(());
    }
}
