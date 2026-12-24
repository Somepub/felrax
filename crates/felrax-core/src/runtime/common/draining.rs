use super::group_results::should_accept_group_envelope;
use super::{
    DEFERRED_GROUP_CAPACITY, DEFERRED_GROUP_TIMEOUT, DISPATCHER_QUEUE_PAUSE_AT,
    DeferredGroupEnvelope, InboundEnvelope, PlatformRuntime, decode_group_id, discovery, now_ts,
    short_binary_id, wire_device_id_from_public_key,
};
use crate::dispatcher::DispatcherEvent;
use crate::felrax_message::envelope::Body;
use std::collections::{HashMap, HashSet};

#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::Ordering;

pub(super) fn refresh_plugin_observers_if_idle(
    platform: &mut PlatformRuntime,
    _wake_tx: &crossbeam_channel::Sender<()>,
) {
    if !platform.observed_state_refresh_pending
        || platform.context.network.replay_status().active
        || platform.context.network.has_inbound()
        || !platform.deferred_groups.is_empty()
        || platform.protocol_worker.has_results()
        || platform.dispatcher.has_queued()
        || platform.dispatcher.has_local_restore()
    {
        return;
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = _wake_tx;
        platform.context.plugins.refresh_observed_state();
        platform.observed_state_refresh_pending = false;
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let running = &platform.observed_state_refresh_running;
        if running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }

        let running = running.clone();
        let plugins = platform.context.plugins.clone();
        let wake_tx = _wake_tx.clone();
        match std::thread::Builder::new()
            .name("felrax-plugin-observers".to_owned())
            .spawn(move || {
                plugins.refresh_observed_state();
                running.store(false, Ordering::Release);
                let _ = wake_tx.try_send(());
            }) {
            Ok(_) => platform.observed_state_refresh_pending = false,
            Err(error) => {
                platform
                    .observed_state_refresh_running
                    .store(false, Ordering::Release);
                log::warn!("Unable to start plugin observer refresh: {error}");
            }
        }
    }
}

pub(super) fn drain_network_into_dispatcher(
    platform: &mut PlatformRuntime,
    drain_budget: usize,
) -> bool {
    let dispatcher = platform.dispatcher.handle();
    let profile_handle = platform.dispatcher.profile();
    let Some(profile) = profile_handle.try_read() else {
        return platform.context.network.has_inbound() || !platform.deferred_groups.is_empty();
    };
    let receive_groups = profile
        .groups
        .active_receive_groups()
        .into_iter()
        .collect::<HashSet<_>>();
    drop(profile);
    let mut roster_senders = HashMap::new();
    let mut requested_rosters = HashSet::new();
    let mut deferred_remaining = platform.deferred_groups.len();

    for iteration in 0..drain_budget {
        if platform.dispatcher.has_interactive_queued()
            || platform.dispatcher.queued_len() >= DISPATCHER_QUEUE_PAUSE_AT
        {
            break;
        }
        let mut deferred = || {
            if deferred_remaining == 0 {
                return None;
            }
            deferred_remaining -= 1;
            platform
                .deferred_groups
                .pop_front()
                .map(|deferred| (deferred.inbound, deferred.first_seen))
        };
        let network = || {
            platform
                .context
                .network
                .try_recv_inbound()
                .map(|inbound| (inbound, web_time::Instant::now()))
        };
        let next = if iteration % 2 == 0 {
            deferred().or_else(network)
        } else {
            network().or_else(deferred)
        };
        let Some((inbound, first_seen)) = next else {
            break;
        };
        let env = inbound.envelope;
        let source = inbound.source;
        let group_allowed = should_accept_group_envelope(&env, &receive_groups);
        // Keep retained records queued until the protocol worker can verify
        // their sender against the group roster.
        let missing_sender_group = if group_allowed && source.is_history() {
            let sender_id = match env.body.as_ref() {
                Some(Body::StaticGroup(payload)) => Some(&payload.sender_device_id),
                Some(Body::Transport(payload)) => Some(&payload.sender_device_id),
                _ => None,
            };
            sender_id
                .zip(decode_group_id(&env.group_id))
                .and_then(|(sender_id, group_id)| {
                    let senders = roster_senders.entry(group_id).or_insert_with(|| {
                        profile_handle
                            .read()
                            .groups
                            .receive_group(group_id)
                            .into_iter()
                            .flat_map(|group| group.members.values())
                            .map(|member| {
                                wire_device_id_from_public_key(&member.signing_public_key)
                            })
                            .collect::<HashSet<_>>()
                    });
                    (!senders.contains(sender_id)).then_some(group_id)
                })
        } else {
            None
        };
        if !group_allowed || missing_sender_group.is_some() {
            if !group_allowed && source.is_route_history() {
                platform
                    .context
                    .network
                    .note_server_history_filtered(&env.transport_uid, "unknown-or-disabled-group");
                platform
                    .context
                    .network
                    .monitor()
                    .mark_discarded(&env.transport_uid, "unknown-or-disabled-group");
                continue;
            }
            if let Some(group_id) = missing_sender_group
                && requested_rosters.insert(group_id)
            {
                discovery::request_group_roster(
                    &platform.context.profile_store,
                    &platform.context.discovery,
                    group_id,
                    now_ts().seconds.max(0) as u64,
                );
            }
            let reason = if missing_sender_group.is_some() {
                "unknown-group-sender"
            } else {
                "unknown-or-disabled-group"
            };
            if first_seen.elapsed() < DEFERRED_GROUP_TIMEOUT {
                if platform.deferred_groups.len() < DEFERRED_GROUP_CAPACITY {
                    platform.deferred_groups.push_back(DeferredGroupEnvelope {
                        inbound: InboundEnvelope {
                            envelope: env,
                            source,
                        },
                        first_seen,
                    });
                    continue;
                }
                let overflow_reason = if missing_sender_group.is_some() {
                    reason
                } else {
                    "deferred-queue-full"
                };
                platform
                    .context
                    .network
                    .note_server_history_filtered(&env.transport_uid, overflow_reason);
                platform
                    .context
                    .network
                    .monitor()
                    .mark_discarded(&env.transport_uid, "deferred-queue-full");
                continue;
            }
            platform
                .context
                .network
                .note_server_history_filtered(&env.transport_uid, reason);
            platform
                .context
                .network
                .monitor()
                .mark_discarded(&env.transport_uid, reason);
            log::debug!(
                "Runtime dropped group message={} group={} source={} reason={} timeout={}s",
                short_binary_id(&env.transport_uid),
                short_binary_id(&env.group_id),
                source.wire_name(),
                reason,
                DEFERRED_GROUP_TIMEOUT.as_secs(),
            );
            continue;
        }
        if matches!(env.body, Some(Body::Discovery(_))) {
            if !dispatcher.dispatch(DispatcherEvent::NetworkControl {
                envelope: env,
                source,
            }) {
                log::error!("Runtime failed to queue discovery message");
            }
            continue;
        }
        if matches!(env.body, Some(Body::StaticGroup(_) | Body::Transport(_))) {
            if !platform
                .protocol_worker
                .handle()
                .submit_inbound(env.clone(), source)
            {
                platform.deferred_groups.push_front(DeferredGroupEnvelope {
                    inbound: InboundEnvelope {
                        envelope: env,
                        source,
                    },
                    first_seen,
                });
                log::trace!("Runtime deferred inbound group message while worker queue is full");
                break;
            }
            continue;
        }
        log::trace!(
            "Runtime draining network message={} body={}",
            short_binary_id(&env.transport_uid),
            match env.body.as_ref() {
                Some(Body::ReplayStatus(_)) => "replay-status",
                Some(Body::Discovery(_)) => "discovery",
                Some(Body::Ack(_)) => "ack",
                Some(Body::StaticGroup(_)) => "static-group",
                Some(Body::Transport(_)) => "transport",
                None => "none",
            }
        );

        dispatcher.dispatch(DispatcherEvent::NetworkControl {
            envelope: env,
            source,
        });
    }
    platform.context.network.has_inbound() || !platform.deferred_groups.is_empty()
}
