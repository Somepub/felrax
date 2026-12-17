//! Route inbound group envelopes, verify their payloads, and filter replays.

use super::{
    DecodedGroupApplication, GroupMessageProcessor, GroupMessageWorkerResult, GroupWorkerMetrics,
    group_payload_codec::decode_group_application,
};
use crate::{
    diagnostics::short_binary_id,
    felrax_message::{ApplicationContent, Envelope, command::Cmd, compact_feature, envelope::Body},
    group::{
        GroupId, GroupProtocol, MemberStatus, decode_group_id, discovery, display_group_id,
        presence::PRESENCE_LIVE_WINDOW_SECS,
    },
    map::decode_image_feature,
    network::monitor::NetworkIngressSource,
    profile::wire_device_id_from_public_key,
    time::now_ts,
};
use prost::Message as _;
use std::sync::atomic::Ordering;

#[derive(Debug, Clone, Copy)]
pub(super) enum InboundProtocol {
    StaticGroupKey,
    TransportOnly,
}

impl InboundProtocol {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::StaticGroupKey => "static-group-key",
            Self::TransportOnly => "transport-only",
        }
    }
}

pub(super) enum InboundOutcome {
    Complete(Option<GroupMessageWorkerResult>),
}

pub(super) fn classify(body: &Body) -> Option<InboundProtocol> {
    match body {
        Body::StaticGroup(_) => Some(InboundProtocol::StaticGroupKey),
        Body::Transport(_) => Some(InboundProtocol::TransportOnly),
        _ => None,
    }
}

impl GroupMessageProcessor {
    pub(super) fn process_inbound(
        &mut self,
        envelope: Envelope,
        source: NetworkIngressSource,
        metrics: &GroupWorkerMetrics,
        predecoded: Option<Predecoded>,
    ) -> InboundOutcome {
        if !envelope.transport_uid.is_empty() && !self.accept_envelope_uid(&envelope.transport_uid)
        {
            metrics.deduplicated.fetch_add(1, Ordering::Relaxed);
            self.network
                .monitor()
                .mark_discarded(&envelope.transport_uid, "duplicate-envelope");
            log::trace!(
                "Ignoring duplicate inbound envelope={}",
                short_binary_id(&envelope.transport_uid)
            );
            return InboundOutcome::Complete(None);
        }
        let Some(body) = envelope.body.as_ref() else {
            return InboundOutcome::Complete(None);
        };
        let Some(protocol) = classify(body) else {
            return InboundOutcome::Complete(None);
        };
        let configured_protocol = match protocol {
            InboundProtocol::StaticGroupKey => GroupProtocol::StaticGroupKey,
            InboundProtocol::TransportOnly => GroupProtocol::TransportOnly,
        };
        if !configured_protocol.is_available() {
            self.network
                .monitor()
                .mark_discarded(&envelope.transport_uid, "protocol-not-compiled");
            log::warn!(
                "Ignoring {} envelope: protocol is not compiled into this Felrax build",
                protocol.label()
            );
            return InboundOutcome::Complete(None);
        }
        self.persistence.mark_dirty();
        let Some(group_id) = decode_group_id(&envelope.group_id) else {
            return InboundOutcome::Complete(None);
        };
        self.process_group_application(envelope, group_id, protocol, source, metrics, predecoded)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("sender is not a unique known group member")]
struct UnknownGroupSender;

pub(super) struct Predecoded {
    pub(super) signer: [u8; 32],
    pub(super) plaintext: Vec<u8>,
}

impl GroupMessageProcessor {
    fn process_group_application(
        &mut self,
        envelope: Envelope,
        group_id: GroupId,
        protocol: InboundProtocol,
        source: NetworkIngressSource,
        metrics: &GroupWorkerMetrics,
        predecoded: Option<Predecoded>,
    ) -> InboundOutcome {
        let transport_size = envelope.encoded_len();
        let sequence = match envelope.body.as_ref() {
            Some(Body::StaticGroup(payload)) => payload.sequence,
            Some(Body::Transport(payload)) => payload.sequence,
            _ => 0,
        };
        let transaction = self.profile_store.edit_without_save(|profile| {
            let group = profile
                .groups
                .receive_group(group_id)
                .ok_or_else(|| anyhow::anyhow!("unknown or disabled group"))?;
            let group_name = group.name.clone();
            anyhow::ensure!(
                group
                    .members
                    .get(profile.identity.device_id())
                    .is_some_and(|member| member.status == MemberStatus::Active),
                "local device is not an active group member"
            );
            let sender_wire_id = match envelope.body.as_ref() {
                Some(Body::StaticGroup(payload)) => payload.sender_device_id.clone(),
                Some(Body::Transport(payload)) => payload.sender_device_id.clone(),
                _ => anyhow::bail!("expected a shared-key or transport-only payload"),
            };
            let matching_members = group
                .members
                .values()
                .filter(|member| {
                    wire_device_id_from_public_key(&member.signing_public_key) == sender_wire_id
                })
                .collect::<Vec<_>>();
            // Compact IDs identify a roster entry, not a verification key by
            // themselves. Ambiguous prefixes must never select an arbitrary signer.
            if matching_members.len() != 1 {
                return Err(anyhow::Error::new(UnknownGroupSender));
            }
            let member = matching_members[0];
            let sender_device_id = member.device_id.clone();
            if member.status == MemberStatus::Revoked {
                anyhow::bail!("sender is revoked");
            }
            let plaintext = match predecoded
                .filter(|predecoded| predecoded.signer == member.signing_public_key)
            {
                Some(predecoded) => predecoded.plaintext,
                None => decode_group_application(group_id, group, member, &envelope, protocol)?,
            };
            let content = ApplicationContent::decode(plaintext.as_slice())?;
            let sender_public_key = member.signing_public_key;
            let seen_at = now_ts().seconds.max(0) as u64;
            let mut member_activity_changed = false;
            if source == NetworkIngressSource::Stream
                && let Some(member) = profile
                    .groups
                    .entries
                    .values_mut()
                    .find(|g| g.id == group_id)
                    .and_then(|g| g.members.get_mut(&sender_device_id))
            {
                let previous_last_seen = member.last_seen;
                let previous_live_until = member.live_until;
                let was_pending = member.status == MemberStatus::Pending;
                if member.status == MemberStatus::Pending {
                    if let Some(invite_id) = member.invite_id.take() {
                        self.discovery.complete_outbound_invite(&invite_id);
                    }
                    member.status = MemberStatus::Active;
                    member.revoked_at = None;
                }
                member.last_seen = Some(seen_at);
                member.live_until = Some(seen_at.saturating_add(PRESENCE_LIVE_WINDOW_SECS));
                member_activity_changed = was_pending
                    || previous_last_seen != member.last_seen
                    || previous_live_until != member.live_until;
            }
            let self_sender = sender_device_id == profile.identity.device_id();
            anyhow::Ok((
                group_name,
                sender_device_id,
                sender_public_key,
                content,
                self_sender,
                member_activity_changed,
            ))
        });
        let (
            group_name,
            sender_device_id,
            sender_public_key,
            content,
            self_sender,
            member_activity_changed,
        ) = match transaction {
            Ok(value) => value,
            Err(error) => {
                let unknown_group_sender = error.downcast_ref::<UnknownGroupSender>().is_some();
                if unknown_group_sender {
                    self.forget_envelope_uid(&envelope.transport_uid);
                    self.network.forget_inbound_id(&envelope.transport_uid);
                    discovery::request_group_roster(
                        &self.profile_store,
                        &self.discovery,
                        group_id,
                        now_ts().seconds.max(0) as u64,
                    );
                }
                if source.is_history() {
                    self.network
                        .note_server_history_decrypt_failure(&envelope.transport_uid);
                }
                metrics.failed.fetch_add(1, Ordering::Relaxed);
                self.network.monitor().mark_discarded(
                    &envelope.transport_uid,
                    match protocol {
                        InboundProtocol::StaticGroupKey => "static-group-key-processing-failed",
                        InboundProtocol::TransportOnly => "transport-only-processing-failed",
                    },
                );
                log::debug!(
                    "Dropping {} application message={} group={} error={}",
                    protocol.label(),
                    short_binary_id(&envelope.transport_uid),
                    display_group_id(group_id),
                    error,
                );
                return InboundOutcome::Complete(None);
            }
        };
        let replayed = !self
            .replay_guard
            .accept(group_id, sender_public_key, sequence);
        // History can revisit an authenticated message during route reconstruction.
        // Live delivery still rejects duplicate or out-of-window sender sequences.
        if replayed && !source.is_history() {
            self.network
                .monitor()
                .mark_discarded(&envelope.transport_uid, "replayed-sequence");
            return InboundOutcome::Complete(None);
        }
        if replayed {
            log::trace!(
                "Accepting repeated history sequence for route reconstruction group={} sequence={}",
                display_group_id(group_id),
                sequence
            );
        }
        if !source.is_route_history() && !self_sender {
            precache_image_feature(&content);
        }
        if !source.is_route_history() {
            self.network.monitor().annotate_application(
                &envelope.transport_uid,
                group_id,
                &content,
                sequence,
            );
        }
        if self_sender && !source.is_route_history() {
            self.network
                .monitor()
                .mark_self_sent(&envelope.transport_uid);
            self.network
                .monitor()
                .mark_discarded(&envelope.transport_uid, "self-echo");
        }
        InboundOutcome::Complete(Some(GroupMessageWorkerResult::Application(Box::new(
            DecodedGroupApplication {
                envelope,
                group_id,
                group_name,
                content,
                sequence,
                sender_device_id,
                sender_public_key,
                self_sender,
                member_activity_changed,
                transport_size,
                source,
            },
        ))))
    }
}

fn precache_image_feature(content: &ApplicationContent) {
    let feature = match content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    {
        Some(Cmd::AddFeature(add)) => add.feature.as_ref(),
        Some(Cmd::UpdateFeature(update)) => update.feature.as_ref(),
        _ => None,
    };
    let Some(compact_feature::Geom::Image(image)) =
        feature.and_then(|feature| feature.geom.as_ref())
    else {
        return;
    };
    if image.show_on_map {
        let _ = decode_image_feature(image);
    }
}
