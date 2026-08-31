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
        display_group_id, mls, static_key, GroupProtocol,
    },
    network::bus::{NetworkBus, PublishUpdateKind},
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

const PROFILE_PERSIST_INTERVAL: web_time::Duration = web_time::Duration::from_millis(250);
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
    Complete(Option<MlsWorkerResult>),
    Pending,
}

pub(super) struct MlsProcessor {
    profile_store: ProfileStoreHandle,
    network: Arc<NetworkBus>,
    replay_guard: ReplayGuard,
    seen_transport_uids: HashSet<Vec<u8>>,
    seen_transport_order: VecDeque<Vec<u8>>,
    pending_gaps: VecDeque<PendingInbound>,
    last_gap_retry: Instant,
    profile_dirty: bool,
    last_profile_persist: Instant,
}

impl MlsProcessor {
    pub(super) fn new(profile_store: ProfileStoreHandle, network: Arc<NetworkBus>) -> Self {
        Self {
            profile_store,
            network,
            replay_guard: ReplayGuard::default(),
            seen_transport_uids: HashSet::with_capacity(INBOUND_DEDUP_CAPACITY),
            seen_transport_order: VecDeque::with_capacity(INBOUND_DEDUP_CAPACITY),
            pending_gaps: VecDeque::new(),
            last_gap_retry: Instant::now(),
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
        self.retry_pending_gaps(results, runtime_waker, metrics);
        let persist_after = matches!(&job, MlsWorkerJob::Outbound(_));
        if persist_after {
            self.profile_dirty = true;
        }
        match job {
            MlsWorkerJob::Inbound { envelope, source } => {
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

    fn enqueue_gap(
        &mut self,
        envelope: Envelope,
        source: NetworkIngressSource,
        metrics: &MlsWorkerMetrics,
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
        metrics.gaps_held.fetch_add(1, Ordering::Relaxed);
    }

    fn retry_pending_gaps(
        &mut self,
        results: &Sender<MlsWorkerResult>,
        runtime_waker: &RuntimeWaker,
        metrics: &MlsWorkerMetrics,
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
        let Some(body) = envelope.body.as_ref() else { return InboundOutcome::Complete(None); };
        if matches!(body, Body::StaticGroup(_) | Body::Transport(_)) {
            self.profile_dirty = true;
            let Some(group_id) = decode_group_id(&envelope.group_id) else { return InboundOutcome::Complete(None); };
            return self.process_plain_group_application(envelope, group_id, transport_size, source, metrics);
        }
        let Body::Mls(payload) = body else { return InboundOutcome::Complete(None); };
        let group_id = decode_group_id(&envelope.group_id)
            .or_else(|| mls::message_group_id(&payload.message).ok());
        let Some(group_id) = group_id else {
            return InboundOutcome::Complete(None);
        };
        if group_id == group::UNSET {
            return InboundOutcome::Complete(None);
        }
        let kind = MlsMessageKind::try_from(payload.kind).unwrap_or(MlsMessageKind::Unspecified);
        match kind {
            MlsMessageKind::MlsCommit => {
                self.profile_dirty = true;
                InboundOutcome::Complete(self.process_commit(
                    group_id,
                    payload,
                    &envelope.transport_uid,
                ))
            }
            MlsMessageKind::MlsApplication => {
                self.profile_dirty = true;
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
        metrics: &MlsWorkerMetrics,
    ) -> InboundOutcome {
        let transaction = self.profile_store.edit_without_save(|profile| {
            let group = profile.groups.receive_group(group_id)
                .ok_or_else(|| anyhow::anyhow!("unknown or disabled group"))?;
            let group_name = group.name.clone();
            let expected_protocol = match envelope.body.as_ref() {
                Some(Body::StaticGroup(_)) => GroupProtocol::StaticGroupKey,
                Some(Body::Transport(_)) => GroupProtocol::TransportOnly,
                _ => anyhow::bail!("not a plain group payload"),
            };
            anyhow::ensure!(group.protocol == expected_protocol, "group protocol mismatch");
            let sender_device_id = match envelope.body.as_ref() {
                Some(Body::StaticGroup(payload)) => payload.sender_device_id.clone(),
                Some(Body::Transport(payload)) => payload.sender_device_id.clone(),
                _ => anyhow::bail!("not a plain group payload"),
            };
            let member = group.members.get(&sender_device_id)
                .ok_or_else(|| anyhow::anyhow!("sender is not a known group member"))?;
            if member.status == MemberStatus::Revoked { anyhow::bail!("sender is revoked"); }
            let plaintext = match envelope.body.as_ref() {
                Some(Body::StaticGroup(payload)) => {
                    let key = group.static_key().ok_or_else(|| anyhow::anyhow!("static group key unavailable"))?;
                    if payload.signature.is_empty() || !static_key::verify_signature(group_id, payload, &member.signing_public_key) {
                        anyhow::bail!("invalid static group signature");
                    }
                    static_key::decrypt(key, group_id, payload)?
                }
                Some(Body::Transport(payload)) => payload.payload.clone(),
                _ => unreachable!(),
            };
            let content = ApplicationContent::decode(plaintext.as_slice())?;
            let sender_public_key = member.signing_public_key;
            let seen_at = now_ts().seconds.max(0) as u64;
            let mut member_activated = false;
            if let Some(member) = profile.groups.entries.values_mut().find(|g| g.id == group_id).and_then(|g| g.members.get_mut(&sender_device_id)) {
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
            anyhow::Ok((group_name, sender_device_id, sender_public_key, content, self_sender, member_activated))
        });
        let (group_name, sender_device_id, sender_public_key, content, self_sender, member_activated) = match transaction {
            Ok(value) => value,
            Err(error) => {
                metrics.failed.fetch_add(1, Ordering::Relaxed);
                self.network.monitor().mark_discarded(&envelope.transport_uid, "plain-group-processing-failed");
                log::debug!("Dropping group application message={} group={} error={error}", short_binary_id(&envelope.transport_uid), display_group_id(group_id));
                return InboundOutcome::Complete(None);
            }
        };
        if !self.replay_guard.accept(group_id, sender_public_key, content.sequence) {
            self.network.monitor().mark_discarded(&envelope.transport_uid, "replayed-sequence");
            return InboundOutcome::Complete(None);
        }
        self.network.monitor().annotate_inbound_application(&envelope.transport_uid, &content, Some(group_id));
        self.network.monitor().annotate_application(&envelope.transport_uid, group_id, &content);
        InboundOutcome::Complete(Some(MlsWorkerResult::Application(DecodedMlsApplication {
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
        })))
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
            return InboundOutcome::Complete(Some(MlsWorkerResult::ProfileChanged));
        }
        InboundOutcome::Complete(Some(MlsWorkerResult::Application(DecodedMlsApplication {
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
        })))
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
        let mut plain_messages = Vec::new();
        messages.retain(|message| {
            if message.protocol == GroupProtocol::Mls { true } else { plain_messages.push(message.clone()); false }
        });
        for message in plain_messages {
            let result = self.profile_store.edit_without_save(|profile| {
                let group = profile.groups.send_group(message.group_id)
                    .ok_or_else(|| anyhow::anyhow!("unknown or disabled group"))?;
                let identity = profile.identity.clone();
                let envelope = match message.protocol {
                    GroupProtocol::StaticGroupKey => {
                        let key = group.static_key().ok_or_else(|| anyhow::anyhow!("static group key unavailable"))?;
                        let payload = crate::group::static_key::encrypt_signed(&identity, key, group.id, message.content.sequence, &message.content.encode_to_vec())?;
                        EnvelopeBuilder::static_group(group.id, payload)
                    }
                    GroupProtocol::TransportOnly => {
                        let payload = crate::felrax_message::TransportPayload {
                            sender_device_id: identity.device_id().to_owned(),
                            sequence: message.content.sequence,
                            payload: message.content.encode_to_vec(),
                            signature: Vec::new(),
                        };
                        EnvelopeBuilder::transport(group.id, payload)
                    }
                    GroupProtocol::Mls => unreachable!(),
                };
                anyhow::Ok(envelope)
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
                    self.network.send_envelope_with_policy(envelope, message.publication.map(|p| (p, message.group_id)), message.policy);
                    group::discovery::observe_local_group_activity(message.group_id, now_ts().seconds.max(0) as u64);
                    self.network.monitor().annotate_application(&transport_uid, message.group_id, &message.content);
                    if let Some(object_id) = message.object_id { completed.push(OutboundObjectUpdate { object_id, group_id: message.group_id, envelope_bytes }); }
                }
                Err(error) => {
                    metrics.failed.fetch_add(1, Ordering::Relaxed);
                    log::error!("Failed to publish {} group message group=\"{}\": {error}", message.protocol.label(), message.group_name);
                    if let Some(publication) = message.publication { publication.update(message.group_id, PublishUpdateKind::Failed { reason: error.to_string() }); }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::load_profile_store;

    #[test]
    fn inbound_transport_uid_is_accepted_once() {
        let directory =
            std::env::temp_dir().join(format!("felrax-mls-dedup-{}", uuid::Uuid::new_v4()));
        let profile_store = load_profile_store(directory);
        let mut processor = MlsProcessor::new(profile_store, Arc::new(NetworkBus::new()));

        assert!(processor.accept_transport_uid(b"message-1"));
        assert!(!processor.accept_transport_uid(b"message-1"));
        assert!(processor.accept_transport_uid(b"message-2"));
    }
}
