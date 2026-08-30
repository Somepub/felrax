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

const PROFILE_PERSIST_INTERVAL: web_time::Duration = web_time::Duration::from_millis(250);

pub(super) struct MlsProcessor {
    profile_store: ProfileStoreHandle,
    network: Arc<NetworkBus>,
    replay_guard: ReplayGuard,
    profile_dirty: bool,
    last_profile_persist: Instant,
}

impl MlsProcessor {
    pub(super) fn new(profile_store: ProfileStoreHandle, network: Arc<NetworkBus>) -> Self {
        Self {
            profile_store,
            network,
            replay_guard: ReplayGuard::default(),
            profile_dirty: false,
            last_profile_persist: Instant::now(),
        }
    }

    pub(super) fn process(
        &mut self,
        job: MlsWorkerJob,
        results: &Sender<MlsWorkerResult>,
        runtime_waker: &RuntimeWaker,
        metrics: &MlsWorkerMetrics,
    ) {
        let persist_after = matches!(
            &job,
            MlsWorkerJob::Inbound { .. } | MlsWorkerJob::Outbound(_)
        );
        if persist_after {
            self.profile_dirty = true;
        }
        match job {
            MlsWorkerJob::Inbound { envelope, source } => {
                if let Some(result) = self.process_inbound(envelope, source, metrics) {
                    if results.send(result).is_ok() {
                        wake(runtime_waker);
                    }
                }
            }
            MlsWorkerJob::Outbound(messages) => {
                self.process_outbound(messages, metrics, results, runtime_waker)
            }
            MlsWorkerJob::Barrier(done) => {
                self.persist_profile(true);
                let _ = done.send(());
            }
            MlsWorkerJob::Stop(done) => {
                self.persist_profile(true);
                let _ = done.send(());
            }
        }
        self.persist_profile(false);
    }

    fn persist_profile(&mut self, force: bool) {
        if self.profile_dirty
            && (force || self.last_profile_persist.elapsed() >= PROFILE_PERSIST_INTERVAL)
        {
            self.profile_store.save();
            self.last_profile_persist = Instant::now();
            self.profile_dirty = false;
        }
    }

    fn process_inbound(
        &mut self,
        envelope: Envelope,
        source: crate::network::monitor::NetworkIngressSource,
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
            MlsMessageKind::MlsCommit => {
                self.process_commit(group_id, payload, &envelope.transport_uid)
            }
            MlsMessageKind::MlsApplication => {
                self.process_application(envelope, group_id, transport_size, source, metrics)
            }
            _ => None,
        }
    }

    fn process_commit(
        &self,
        group_id: GroupId,
        payload: &MlsPayload,
        transport_uid: &[u8],
    ) -> Option<MlsWorkerResult> {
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
                Some(MlsWorkerResult::ProfileChanged)
            }
            Err(error) => {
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

    fn process_application(
        &mut self,
        envelope: Envelope,
        group_id: GroupId,
        transport_size: usize,
        source: crate::network::monitor::NetworkIngressSource,
        metrics: &MlsWorkerMetrics,
    ) -> Option<MlsWorkerResult> {
        let transaction = self.profile_store.edit_without_save(|profile| {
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
                            .mark_discarded(&envelope.transport_uid, "self-echo");
                        log::trace!(
                            "Ignoring echoed local MLS application message={}",
                            short_binary_id(&envelope.transport_uid)
                        )
                    }
                    Some(mls_rs::error::MlsError::KeyMissing(generation)) => {
                        self.network
                            .monitor()
                            .mark_discarded(&envelope.transport_uid, "history-key-unavailable");
                        log::trace!(
                            "Ignoring MLS application message={} group={} generation={generation}: this device already consumed it, so its ratchet key is gone (expected for replayed history)",
                            short_binary_id(&envelope.transport_uid),
                            display_group_id(group_id)
                        )
                    }
                    _ => {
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
                return None;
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
            self.network
                .monitor()
                .mark_discarded(&envelope.transport_uid, "replayed-sequence");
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
            source,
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
        let encrypted = self.profile_store.edit_without_save(|profile| {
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
                    group::discovery::observe_local_group_activity(
                        message.group_id,
                        now_ts().seconds.max(0) as u64,
                    );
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
