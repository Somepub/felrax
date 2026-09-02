use super::{
    GroupWorkerJob, GroupWorkerMetrics, RuntimeWaker,
    inbound::InboundProtocol,
    outbound,
    persistence::ProfilePersistence,
    protocols::{decode_plain_group_application, encode_plain_group_envelope},
    types::{
        DecodedGroupApplication, GroupMessageWorkerResult, OutboundGroupMessage,
        OutboundObjectUpdate,
    },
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
    network::bus::{NetworkBus, PublishDisposition, PublishUpdateKind},
    network::monitor::NetworkIngressSource,
    profile::ProfileStoreHandle,
    time::now_ts,
};
use crossbeam_channel::Sender;
use prost::Message as _;
use std::{
    collections::{BTreeSet, HashSet, VecDeque},
    sync::{Arc, atomic::Ordering},
};
use web_time::Instant;

const INBOUND_DEDUP_CAPACITY: usize = 16_384;
const PENDING_GAP_CAPACITY: usize = 2_048;
const PENDING_GAP_TTL: web_time::Duration = web_time::Duration::from_secs(15);
const PENDING_GAP_RETRY: web_time::Duration = web_time::Duration::from_millis(100);

struct PendingInbound {
    envelope: Envelope,
    source: NetworkIngressSource,
    queued_at: Instant,
}

enum InboundOutcome {
    Complete(Option<GroupMessageWorkerResult>),
    Pending,
}

pub(super) struct GroupMessageProcessor {
    profile_store: ProfileStoreHandle,
    network: Arc<NetworkBus>,
    replay_guard: ReplayGuard,
    seen_transport_uids: HashSet<Vec<u8>>,
    seen_transport_order: VecDeque<Vec<u8>>,
    pending_gaps: VecDeque<PendingInbound>,
    last_gap_retry: Instant,
    persistence: ProfilePersistence,
}

impl GroupMessageProcessor {
    pub(super) fn new(profile_store: ProfileStoreHandle, network: Arc<NetworkBus>) -> Self {
        Self {
            profile_store,
            network,
            replay_guard: ReplayGuard::default(),
            seen_transport_uids: HashSet::with_capacity(INBOUND_DEDUP_CAPACITY),
            seen_transport_order: VecDeque::with_capacity(INBOUND_DEDUP_CAPACITY),
            pending_gaps: VecDeque::new(),
            last_gap_retry: Instant::now(),
            persistence: ProfilePersistence::new(),
        }
    }

    pub(super) fn process(
        &mut self,
        job: GroupWorkerJob,
        results: &Sender<GroupMessageWorkerResult>,
        runtime_waker: &RuntimeWaker,
        metrics: &GroupWorkerMetrics,
    ) {
        metrics.processed.fetch_add(1, Ordering::Relaxed);
        self.retry_pending_gaps(results, runtime_waker, metrics);
        // MLS ratchets and transport-facing effects are committed state. Persist them
        // before acknowledging the worker job so a crash cannot advance in-memory
        // state while the durable profile still contains the previous epoch.
        let persist_after = matches!(
            &job,
            GroupWorkerJob::Inbound { .. } | GroupWorkerJob::Outbound(_)
        );
        if persist_after {
            self.persistence.mark_dirty();
        }
        match job {
            GroupWorkerJob::Inbound { envelope, source } => {
                let pending_envelope = envelope.clone();
                let pending_source = source.clone();
                match self.process_inbound(envelope, source, metrics, true) {
                    InboundOutcome::Complete(Some(result)) => {
                        if results.send(result).is_ok() {
                            wake(runtime_waker);
                        }
                    }
                    InboundOutcome::Pending => {
                        self.enqueue_gap(pending_envelope, pending_source, metrics);
                    }
                    _ => {}
                }
            }
            GroupWorkerJob::Outbound(messages) => {
                self.process_outbound(messages, metrics, results, runtime_waker)
            }
            GroupWorkerJob::Barrier(done) => {
                self.persistence.flush(&self.profile_store, true);
                let _ = done.send(());
            }
            GroupWorkerJob::Stop(done) => {
                self.persistence.flush(&self.profile_store, true);
                let _ = done.send(());
            }
        }
        self.persistence.flush(&self.profile_store, persist_after);
    }

    fn enqueue_gap(
        &mut self,
        envelope: Envelope,
        source: NetworkIngressSource,
        metrics: &GroupWorkerMetrics,
    ) {
        if self.pending_gaps.len() >= PENDING_GAP_CAPACITY {
            if let Some(expired) = self.pending_gaps.pop_front() {
                self.network
                    .monitor()
                    .mark_discarded(&expired.envelope.transport_uid, "mls-gap-overflow");
                metrics.gaps_expired.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.pending_gaps.push_back(PendingInbound {
            envelope,
            source,
            queued_at: Instant::now(),
        });
        let transport_uid = &self
            .pending_gaps
            .back()
            .expect("gap was just inserted")
            .envelope
            .transport_uid;
        self.network
            .monitor()
            .mark_deferred(transport_uid, "mls-gap");
        metrics.gaps_held.fetch_add(1, Ordering::Relaxed);
    }

    fn retry_pending_gaps(
        &mut self,
        results: &Sender<GroupMessageWorkerResult>,
        runtime_waker: &RuntimeWaker,
        metrics: &GroupWorkerMetrics,
    ) {
        if self.pending_gaps.is_empty() || self.last_gap_retry.elapsed() < PENDING_GAP_RETRY {
            return;
        }
        self.last_gap_retry = Instant::now();
        let attempts = self.pending_gaps.len().min(64);
        for _ in 0..attempts {
            let Some(pending) = self.pending_gaps.pop_front() else {
                break;
            };
            if pending.queued_at.elapsed() >= PENDING_GAP_TTL {
                self.network
                    .monitor()
                    .mark_discarded(&pending.envelope.transport_uid, "mls-gap-timeout");
                metrics.gaps_expired.fetch_add(1, Ordering::Relaxed);
                log::warn!(
                    "MLS gap recovery expired message={} after {}s; group resynchronization is required",
                    short_binary_id(&pending.envelope.transport_uid),
                    PENDING_GAP_TTL.as_secs()
                );
                continue;
            }
            let retry_envelope = pending.envelope.clone();
            let retry_source = pending.source.clone();
            match self.process_inbound(retry_envelope, retry_source, metrics, false) {
                InboundOutcome::Pending => self.pending_gaps.push_back(pending),
                InboundOutcome::Complete(Some(result)) => {
                    metrics.gaps_recovered.fetch_add(1, Ordering::Relaxed);
                    self.network
                        .monitor()
                        .mark_replayed(&pending.envelope.transport_uid);
                    if results.send(result).is_ok() {
                        wake(runtime_waker);
                    }
                }
                InboundOutcome::Complete(None) => {
                    metrics.gaps_recovered.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    fn process_inbound(
        &mut self,
        envelope: Envelope,
        source: crate::network::monitor::NetworkIngressSource,
        metrics: &GroupWorkerMetrics,
        check_duplicate: bool,
    ) -> InboundOutcome {
        if check_duplicate
            && !envelope.transport_uid.is_empty()
            && !self.accept_transport_uid(&envelope.transport_uid)
        {
            metrics.deduplicated.fetch_add(1, Ordering::Relaxed);
            self.network
                .monitor()
                .mark_discarded(&envelope.transport_uid, "duplicate-envelope");
            log::trace!(
                "Ignoring duplicate inbound MLS envelope={}",
                short_binary_id(&envelope.transport_uid)
            );
            return InboundOutcome::Complete(None);
        }
        let transport_size = envelope.encoded_len();
        let Some(body) = envelope.body.as_ref() else {
            return InboundOutcome::Complete(None);
        };
        let Some(protocol) = super::inbound::classify(body) else {
            return InboundOutcome::Complete(None);
        };
        if matches!(&protocol, InboundProtocol::Plain) {
            self.persistence.mark_dirty();
            let Some(group_id) = decode_group_id(&envelope.group_id) else {
                return InboundOutcome::Complete(None);
            };
            return self.process_plain_group_application(
                envelope,
                group_id,
                transport_size,
                source,
                metrics,
            );
        }
        let Body::Mls(payload) = body else {
            return InboundOutcome::Complete(None);
        };
        let group_id = decode_group_id(&envelope.group_id)
            .or_else(|| mls::message_group_id(&payload.message).ok());
        let Some(group_id) = group_id else {
            return InboundOutcome::Complete(None);
        };
        if group_id == group::UNSET {
            return InboundOutcome::Complete(None);
        }
        let InboundProtocol::Mls(kind) = protocol else {
            unreachable!()
        };
        match kind {
            MlsMessageKind::MlsCommit => {
                self.persistence.mark_dirty();
                InboundOutcome::Complete(self.process_commit(
                    group_id,
                    payload,
                    &envelope.transport_uid,
                ))
            }
            MlsMessageKind::MlsApplication => {
                self.persistence.mark_dirty();
                self.process_application(envelope, group_id, transport_size, source, metrics)
            }
            _ => InboundOutcome::Complete(None),
        }
    }

    fn process_plain_group_application(
        &mut self,
        envelope: Envelope,
        group_id: GroupId,
        transport_size: usize,
        source: NetworkIngressSource,
        metrics: &GroupWorkerMetrics,
    ) -> InboundOutcome {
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
                .find(|g| g.id == group_id)
                .and_then(|g| g.members.get_mut(&sender_device_id))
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
                metrics.failed.fetch_add(1, Ordering::Relaxed);
                self.network
                    .monitor()
                    .mark_discarded(&envelope.transport_uid, "plain-group-processing-failed");
                log::debug!(
                    "Dropping group application message={} group={} error={error}",
                    short_binary_id(&envelope.transport_uid),
                    display_group_id(group_id)
                );
                return InboundOutcome::Complete(None);
            }
        };
        if !self
            .replay_guard
            .accept(group_id, sender_public_key, content.sequence)
        {
            self.network
                .monitor()
                .mark_discarded(&envelope.transport_uid, "replayed-sequence");
            return InboundOutcome::Complete(None);
        }
        self.network.monitor().annotate_inbound_application(
            &envelope.transport_uid,
            &content,
            Some(group_id),
        );
        self.network
            .monitor()
            .annotate_application(&envelope.transport_uid, group_id, &content);
        InboundOutcome::Complete(Some(GroupMessageWorkerResult::Application(
            DecodedGroupApplication {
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
            },
        )))
    }

    fn accept_transport_uid(&mut self, transport_uid: &[u8]) -> bool {
        if !self.seen_transport_uids.insert(transport_uid.to_vec()) {
            return false;
        }
        self.seen_transport_order.push_back(transport_uid.to_vec());
        if self.seen_transport_order.len() > INBOUND_DEDUP_CAPACITY {
            if let Some(oldest) = self.seen_transport_order.pop_front() {
                self.seen_transport_uids.remove(&oldest);
            }
        }
        true
    }

    fn process_commit(
        &self,
        group_id: GroupId,
        payload: &MlsPayload,
        transport_uid: &[u8],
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
        metrics: &GroupWorkerMetrics,
    ) -> InboundOutcome {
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
                    Some(mls_rs::error::MlsError::InvalidFutureGeneration(_))
                    | Some(mls_rs::error::MlsError::InvalidEpoch) => {
                        log::debug!(
                            "Holding MLS application message={} group={} until history/commit recovery (error={error})",
                            short_binary_id(&envelope.transport_uid),
                            display_group_id(group_id)
                        );
                        return InboundOutcome::Pending;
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

    fn process_outbound(
        &self,
        mut messages: Vec<OutboundGroupMessage>,
        metrics: &GroupWorkerMetrics,
        results: &Sender<GroupMessageWorkerResult>,
        runtime_waker: &RuntimeWaker,
    ) {
        let started = Instant::now();
        let mut completed = Vec::new();
        let mut pli_completed = Vec::new();
        for message in &mut messages {
            message.content.sequence = self.profile_store.next_sequence();
        }
        let (messages, plain_messages) = outbound::partition(messages);
        for message in plain_messages {
            let result = self.profile_store.edit_without_save(|profile| {
                let group = profile
                    .groups
                    .send_group(message.group_id)
                    .ok_or_else(|| anyhow::anyhow!("unknown or disabled group"))?;
                encode_plain_group_envelope(
                    &profile.identity,
                    group.id,
                    message.protocol,
                    group.static_key(),
                    message.content.sequence,
                    &message.content,
                )
            });
            match result {
                Ok(envelope) => {
                    let envelope_bytes = envelope.encoded_len();
                    let transport_uid = envelope.transport_uid.clone();
                    log::debug!(
                        "APP TX {} protocol={} group=\"{}\" message={} sequence={} payload={}B env={}B",
                        message.summary,
                        message.protocol.label(),
                        message.group_name,
                        short_binary_id(&transport_uid),
                        message.content.sequence,
                        message.content.encoded_len(),
                        envelope_bytes,
                    );
                    let disposition = self.network.send_envelope_with_policy(
                        envelope,
                        message.publication.map(|p| (p, message.group_id)),
                        message.policy,
                    );
                    if matches!(disposition, PublishDisposition::Failed) {
                        metrics.failed.fetch_add(1, Ordering::Relaxed);
                        if message.is_pli {
                            pli_completed.push((message.group_id, false));
                        }
                        log::error!(
                            "Group-message worker failed to queue {} group=\"{}\"",
                            message.protocol.label(),
                            message.group_name
                        );
                        continue;
                    }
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
                    if message.is_pli {
                        pli_completed.push((message.group_id, true));
                    }
                }
                Err(error) => {
                    metrics.failed.fetch_add(1, Ordering::Relaxed);
                    log::error!(
                        "Failed to publish {} group message group=\"{}\": {error}",
                        message.protocol.label(),
                        message.group_name
                    );
                    if let Some(publication) = message.publication {
                        publication.update(
                            message.group_id,
                            PublishUpdateKind::Failed {
                                reason: error.to_string(),
                            },
                        );
                    }
                    if message.is_pli {
                        pli_completed.push((message.group_id, false));
                    }
                }
            }
        }
        let encryption_inputs = messages
            .iter()
            .map(|message| (message.group_id, message.content.encode_to_vec()))
            .collect::<Vec<_>>();
        let encrypted = self.profile_store.edit_without_save(|profile| {
            mls::encrypt_application_messages(&mut profile.identity, &encryption_inputs)
        });
        let encrypted = match encrypted {
            Ok(encrypted) => encrypted,
            Err(error) => messages
                .iter()
                .map(|_| Err(anyhow::anyhow!("MLS encryption batch failed: {error}")))
                .collect(),
        };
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
                    let disposition =
                        self.network
                            .send_envelope_with_policy(envelope, tracking, message.policy);
                    if matches!(disposition, PublishDisposition::Failed) {
                        metrics.failed.fetch_add(1, Ordering::Relaxed);
                        if message.is_pli {
                            pli_completed.push((message.group_id, false));
                        }
                        log::error!(
                            "Group-message worker failed to queue MLS group=\"{}\"",
                            message.group_name
                        );
                        continue;
                    }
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
                    if message.is_pli {
                        pli_completed.push((message.group_id, true));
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
                    if message.is_pli {
                        pli_completed.push((message.group_id, false));
                    }
                }
            }
        }
        if !completed.is_empty()
            && results
                .send(GroupMessageWorkerResult::OutboundCompleted(completed))
                .is_ok()
        {
            wake(runtime_waker);
        }
        for (group_id, success) in pli_completed {
            if results
                .send(GroupMessageWorkerResult::PliCompleted { group_id, success })
                .is_ok()
            {
                wake(runtime_waker);
            }
        }
        let elapsed = started.elapsed();
        if elapsed.as_millis() >= 16 {
            log::debug!(
                "Group-message worker outbound batch crypto+persist={}ms",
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::load_profile_store;

    #[test]
    fn inbound_transport_uid_is_accepted_once() {
        let directory =
            std::env::temp_dir().join(format!("felrax-mls-dedup-{}", uuid::Uuid::new_v4()));
        let profile_store = load_profile_store(directory);
        let mut processor = GroupMessageProcessor::new(profile_store, Arc::new(NetworkBus::new()));

        assert!(processor.accept_transport_uid(b"message-1"));
        assert!(!processor.accept_transport_uid(b"message-1"));
        assert!(processor.accept_transport_uid(b"message-2"));
    }
}
