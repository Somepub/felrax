//! Outbound message processing for the network protocol worker.

use super::{
    GroupMessageProcessor, GroupMessageWorkerResult, GroupWorkerMetrics, OutboundGroupMessage,
    OutboundObjectUpdate, RuntimeWaker, group_payload_codec::encode_group_envelope,
    processor::wake,
};
use crate::{
    diagnostics::short_binary_id,
    group::{GroupId, MemberStatus},
    network::bus::{PublishDisposition, PublishUpdateKind},
    time::now_ts,
};
use crossbeam_channel::Sender;
use prost::Message as _;
use std::{collections::HashMap, sync::atomic::Ordering};
use web_time::Instant;

const MAX_TRANSIENTS_PER_GROUP: usize = 256;

/// Keep the latest replaceable update per group/slot while preserving distinct events. Only
/// messages with a coalesce key participate in replacement. The per-group transient bound applies
/// only to keyed messages that are not persisted as state, so a burst of distinct map objects is
/// never dropped.
pub(super) fn coalesce_outbound(messages: Vec<OutboundGroupMessage>) -> Vec<OutboundGroupMessage> {
    let transient = |message: &OutboundGroupMessage| {
        message.policy.coalesce_key.is_some() && !message.policy.persist_state
    };
    let mut result = Vec::<Option<OutboundGroupMessage>>::with_capacity(messages.len());
    let mut positions = HashMap::<(Vec<u8>, Vec<u8>), usize>::new();
    let mut transients = HashMap::<GroupId, usize>::new();
    for message in messages {
        if let Some(key) = message.policy.coalesce_key.clone()
            && let Some(position) = positions.insert(key, result.len())
            && let Some(replaced) = result.get_mut(position).and_then(Option::take)
            && transient(&replaced)
            && let Some(count) = transients.get_mut(&replaced.group_id)
        {
            *count = count.saturating_sub(1);
        }
        if transient(&message) {
            let count = transients.entry(message.group_id).or_default();
            if *count >= MAX_TRANSIENTS_PER_GROUP
                && let Some(oldest) = result.iter_mut().find(|item| {
                    item.as_ref()
                        .is_some_and(|item| item.group_id == message.group_id && transient(item))
                })
            {
                *oldest = None;
                *count = count.saturating_sub(1);
            }
            *count += 1;
        }
        result.push(Some(message));
    }
    result.into_iter().flatten().collect()
}

impl GroupMessageProcessor {
    pub(super) fn process_outbound(
        &self,
        mut messages: Vec<OutboundGroupMessage>,
        metrics: &GroupWorkerMetrics,
        results: &Sender<GroupMessageWorkerResult>,
        runtime_waker: &RuntimeWaker,
    ) {
        let started = Instant::now();
        let mut completed = Vec::new();
        let mut pli_completed = Vec::new();
        messages.retain(|message| {
            if message.protocol.is_available() {
                return true;
            }
            metrics.failed.fetch_add(1, Ordering::Relaxed);
            if let Some(publication) = &message.publication {
                publication.update(
                    message.group_id,
                    PublishUpdateKind::Failed {
                        reason: "group protocol is not compiled in".to_owned(),
                    },
                );
            }
            if message.is_pli {
                pli_completed.push((message.group_id, false));
            }
            log::error!(
                "Unable to publish {} group=\"{}\": protocol is not compiled in",
                message.protocol.label(),
                message.group_name
            );
            false
        });
        for message in &mut messages {
            message.sequence = self.profile_store.next_sequence();
        }
        for message in messages {
            let result = self.profile_store.edit_without_save(|profile| {
                let group = profile
                    .groups
                    .send_group(message.group_id)
                    .ok_or_else(|| anyhow::anyhow!("unknown or disabled group"))?;
                anyhow::ensure!(
                    group
                        .members
                        .get(profile.identity.device_id())
                        .is_some_and(|member| member.status == MemberStatus::Active),
                    "local device is not an active group member"
                );
                encode_group_envelope(
                    &profile.identity,
                    group.id,
                    message.protocol,
                    group.shared_key(),
                    message.sequence,
                    &message.content,
                    &message.policy,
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
                        message.sequence,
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
                    self.discovery.observe_local_group_activity(
                        message.group_id,
                        now_ts().seconds.max(0) as u64,
                    );
                    self.network.monitor().annotate_application(
                        &transport_uid,
                        message.group_id,
                        &message.content,
                        message.sequence,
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
        if elapsed.as_millis() >= 32 {
            log::debug!(
                "Group-message worker outbound batch crypto+persist={}ms",
                elapsed.as_millis()
            );
        }
    }
}
