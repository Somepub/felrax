use super::{
    GroupMessageProcessor, GroupMessageWorkerResult, GroupWorkerMetrics, OutboundGroupMessage,
    OutboundObjectUpdate, RuntimeWaker, processor::wake,
    protocols::encode_stateless_group_envelope,
};
use crate::{
    diagnostics::short_binary_id,
    envelope::EnvelopeBuilder,
    felrax_message::MlsMessageKind,
    group::{GroupId, mls},
    network::bus::{PublishDisposition, PublishUpdateKind},
    time::now_ts,
};
use crossbeam_channel::Sender;
use prost::Message as _;
use std::{collections::HashMap, sync::atomic::Ordering};
use web_time::Instant;

const MAX_TRANSIENTS_PER_GROUP: usize = 256;

pub(super) fn coalesce_outbound(messages: Vec<OutboundGroupMessage>) -> Vec<OutboundGroupMessage> {
    let mut result = Vec::<Option<OutboundGroupMessage>>::with_capacity(messages.len());
    let mut positions = HashMap::<(Vec<u8>, Vec<u8>), usize>::new();
    let mut group_counts = HashMap::<GroupId, usize>::new();
    for message in messages {
        if let Some(key) = message.policy.coalesce_key.clone() {
            if let Some(position) = positions.insert(key, result.len())
                && let Some(replaced) = result.get_mut(position)
            {
                if replaced.is_some() {
                    *replaced = None;
                    if let Some(count) = group_counts.get_mut(&message.group_id) {
                        *count = count.saturating_sub(1);
                    }
                }
            }
            let count = group_counts.entry(message.group_id).or_default();
            if *count >= MAX_TRANSIENTS_PER_GROUP {
                if let Some((position, _)) = result.iter().enumerate().find(|(_, item)| {
                    item.as_ref().is_some_and(|item| {
                        item.group_id == message.group_id && item.policy.coalesce_key.is_some()
                    })
                }) {
                    result[position] = None;
                    *count = count.saturating_sub(1);
                }
            }
            *count += 1;
        }
        result.push(Some(message));
    }
    result.into_iter().flatten().collect()
}

/// Split ordered MLS work from stateless protocols. Static group-key and
/// transport-only messages do not share MLS's ratchet or ordering state.
fn partition_ordered_and_stateless(
    messages: Vec<OutboundGroupMessage>,
) -> (Vec<OutboundGroupMessage>, Vec<OutboundGroupMessage>) {
    messages
        .into_iter()
        .partition(|message| message.protocol.preserves_order())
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
            message.content.sequence = self.profile_store.next_sequence();
        }
        let (messages, stateless_messages) = partition_ordered_and_stateless(messages);
        for message in stateless_messages {
            let result = self.profile_store.edit_without_save(|profile| {
                let group = profile
                    .groups
                    .send_group(message.group_id)
                    .ok_or_else(|| anyhow::anyhow!("unknown or disabled group"))?;
                encode_stateless_group_envelope(
                    &profile.identity,
                    group.id,
                    message.protocol,
                    group.shared_key(),
                    message.content.sequence,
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
                    self.discovery.observe_local_group_activity(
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
                    self.discovery.observe_local_group_activity(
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
