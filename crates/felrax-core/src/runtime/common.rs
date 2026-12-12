//! Shared runtime behavior used by native and WebAssembly hosts.

use super::RuntimeShared;
use crate::diagnostics::short_binary_id;
use crate::felrax_message::{Envelope, command::Cmd, envelope::Body};
use crate::group::{GroupId, decode_group_id, discovery};
use crate::map;
use crate::map::{
    ControllerResult, LocalPersistenceSnapshot, MapError, PliFreshness, PliLocationUpdate,
};
use crate::network::{
    bus::InboundEnvelope,
    monitor::NetworkIngressSource,
    protocol_worker::{DecodedGroupApplication, GroupMessageWorkerResult},
};
use crate::profile::wire_device_id_from_public_key;
use crate::time::now_ts;
use crate::{
    dispatcher::DispatcherEvent,
    platform::{DeferredGroupEnvelope, PlatformRuntime},
};
use galileo::SharedMap;
use std::collections::{HashMap, HashSet};
use web_time::Duration;
use web_time::Instant;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::Ordering;

#[cfg(not(target_arch = "wasm32"))]
const NETWORK_DRAIN_BUDGET: usize = 512;

#[cfg(target_arch = "wasm32")]
const NETWORK_DRAIN_BUDGET: usize = 8;

#[cfg(not(target_arch = "wasm32"))]
const GROUP_RESULT_DRAIN_BUDGET: usize = 4096;

#[cfg(target_arch = "wasm32")]
const GROUP_RESULT_DRAIN_BUDGET: usize = 8;

#[cfg(not(target_arch = "wasm32"))]
const DISPATCH_BUDGET: usize = 256;

#[cfg(target_arch = "wasm32")]
const DISPATCH_BUDGET: usize = 16;

#[cfg(not(target_arch = "wasm32"))]
const LOCAL_RESTORE_BUDGET: usize = 8;

#[cfg(not(target_arch = "wasm32"))]
const STARTUP_LOCAL_RESTORE_BUDGET: usize = 64;

#[cfg(target_arch = "wasm32")]
const STARTUP_LOCAL_RESTORE_BUDGET: usize = 16;

#[cfg(target_arch = "wasm32")]
const LOCAL_RESTORE_BUDGET: usize = 8;

#[cfg(not(target_arch = "wasm32"))]
const LOCAL_RESTORE_WORK_BUDGET: Duration = Duration::from_millis(2);

#[cfg(not(target_arch = "wasm32"))]
const STARTUP_LOCAL_RESTORE_WORK_BUDGET: Duration = Duration::from_millis(8);

#[cfg(target_arch = "wasm32")]
const STARTUP_LOCAL_RESTORE_WORK_BUDGET: Duration = Duration::from_millis(4);

#[cfg(not(target_arch = "wasm32"))]
const STARTUP_NETWORK_DRAIN_BUDGET: usize = 128;

#[cfg(target_arch = "wasm32")]
const STARTUP_NETWORK_DRAIN_BUDGET: usize = 8;

#[cfg(not(target_arch = "wasm32"))]
const STARTUP_GROUP_RESULT_DRAIN_BUDGET: usize = 128;

#[cfg(target_arch = "wasm32")]
const STARTUP_GROUP_RESULT_DRAIN_BUDGET: usize = 8;

#[cfg(not(target_arch = "wasm32"))]
const STARTUP_DISPATCH_BUDGET: usize = 64;

#[cfg(target_arch = "wasm32")]
const STARTUP_DISPATCH_BUDGET: usize = 16;

#[cfg(target_arch = "wasm32")]
const LOCAL_RESTORE_WORK_BUDGET: Duration = Duration::from_millis(2);

#[cfg(not(target_arch = "wasm32"))]
const MAP_LOCK_WORK_BUDGET: Duration = Duration::from_millis(4);

#[cfg(target_arch = "wasm32")]
const MAP_LOCK_WORK_BUDGET: Duration = Duration::from_millis(2);

const PLI_MAINTENANCE_INTERVAL: Duration = Duration::from_secs(30);
const DISPLAY_SCALE_REFRESH_BUDGET: usize = 1;
const SLOW_PASS_THRESHOLD: Duration = Duration::from_millis(250);
const STARTUP_CONTENTION_WINDOW: Duration = Duration::from_secs(5);
const DEFERRED_GROUP_TIMEOUT: Duration = Duration::from_secs(30);
const DEFERRED_GROUP_CAPACITY: usize = 4096;
const DISPATCHER_QUEUE_PAUSE_AT: usize = 4096;

struct GroupResultDrain {
    remaining: bool,
    route_samples: Vec<(PliLocationUpdate, map::RoutePointSource)>,
}

pub(crate) fn process_runtime_once(
    platform: &mut PlatformRuntime,
    map: &SharedMap,
    shared: &RuntimeShared,
) {
    let interaction_waiting = platform.dispatcher.has_interactive_queued();
    if !interaction_waiting {
        platform.protocol_worker.pump();
    }
    let auxiliary_restore_changed = if interaction_waiting {
        false
    } else {
        platform.dispatcher.poll_local_restore()
    };
    for (group_id, sender_uid, timestamp) in platform.dispatcher.take_local_restore_watermarks() {
        platform
            .cache_transient_watermarks
            .entry((0, group_id, sender_uid))
            .and_modify(|cached| *cached = (*cached).max(timestamp))
            .or_insert(timestamp);
    }
    let cache_restore_pending = platform.dispatcher.has_local_restore();
    let network_drain_budget = if cache_restore_pending {
        STARTUP_NETWORK_DRAIN_BUDGET
    } else {
        NETWORK_DRAIN_BUDGET
    };
    let group_result_drain_budget = if cache_restore_pending {
        STARTUP_GROUP_RESULT_DRAIN_BUDGET
    } else {
        GROUP_RESULT_DRAIN_BUDGET
    };
    let network_remaining = if platform.dispatcher.has_interactive_queued()
        || platform.dispatcher.queued_len() >= DISPATCHER_QUEUE_PAUSE_AT
    {
        platform.context.network.has_inbound() || !platform.deferred_groups.is_empty()
    } else {
        drain_network_into_dispatcher(platform, network_drain_budget)
    };
    let mut route_samples = Vec::new();
    let mut group_results_remaining = if platform.dispatcher.has_interactive_queued()
        || platform.dispatcher.queued_len() >= DISPATCHER_QUEUE_PAUSE_AT
    {
        platform.protocol_worker.has_results()
            || !platform.history_transients.is_empty()
            || !platform.pending_transients.is_empty()
    } else {
        let drained =
            drain_group_results_into_dispatcher(platform, false, group_result_drain_budget);
        route_samples.extend(drained.route_samples);
        drained.remaining
    };
    // A fetch-complete cursor must not outrun decoded/application work. Wait for
    // a worker barrier and dispatcher drain before staging the local checkpoint.
    let checkpoint_barrier_requested = platform.context.network.has_pending_server_checkpoints()
        && !platform.context.network.has_inbound()
        && platform.deferred_groups.is_empty()
        && !platform.context.network.replay_status().active
        && !platform.dispatcher.has_interactive_queued()
        && platform.dispatcher.queued_len() < DISPATCHER_QUEUE_PAUSE_AT;
    let replay_barrier_requested = !platform.context.network.replay_status().active
        && !platform.history_transients.is_empty()
        && !platform.context.network.has_inbound()
        && platform.deferred_groups.is_empty()
        && !platform.dispatcher.has_interactive_queued()
        && platform.dispatcher.queued_len() < DISPATCHER_QUEUE_PAUSE_AT;
    let barrier_ready = if checkpoint_barrier_requested || replay_barrier_requested {
        platform.protocol_worker.poll_barrier()
    } else {
        false
    };
    if barrier_ready {
        let drained = drain_group_results_into_dispatcher(
            platform,
            replay_barrier_requested,
            group_result_drain_budget,
        );
        group_results_remaining |= drained.remaining;
        route_samples.extend(drained.route_samples);
    }
    let checkpoint_ready = checkpoint_barrier_requested && barrier_ready;
    platform.dispatcher.flush_local_store();
    let replay_idle = !platform.context.network.has_inbound()
        && platform.deferred_groups.is_empty()
        && !platform.protocol_worker.has_results()
        && platform.history_transients.is_empty()
        && platform.pending_transients.is_empty()
        && !platform.dispatcher.has_queued();
    if replay_idle && checkpoint_ready {
        let checkpoints = platform.context.network.take_pending_server_checkpoints();
        if !checkpoints.is_empty() {
            platform.dispatcher.persist_replay_checkpoints(checkpoints);
            platform.dispatcher.flush_local_store();
        }
    }

    let pli_maintenance_due = {
        let last = *shared.last_pli_maintenance.read();
        last.elapsed() >= PLI_MAINTENANCE_INTERVAL
    };
    let location_maintenance_due = if platform.dispatcher.has_location() {
        platform.context.profile.try_read().is_some_and(|profile| {
            let interval =
                Duration::from_secs(profile.settings.location_interval_seconds().max(1) as u64);
            shared.last_location_maintenance.read().elapsed() >= interval
        })
    } else {
        false
    };
    let pli_send_due = platform.dispatcher.pli_send_due();
    let has_queued = platform.dispatcher.has_queued();
    let has_local_restore = platform.dispatcher.has_local_restore();
    let display_scale_refresh_pending = platform.dispatcher.has_pending_display_scale_refresh();
    refresh_plugin_observers_if_idle(platform, &shared.wake_tx);
    if !has_queued
        && !has_local_restore
        && !auxiliary_restore_changed
        && !pli_maintenance_due
        && !location_maintenance_due
        && !pli_send_due
        && !display_scale_refresh_pending
    {
        record_route_samples(platform, route_samples);
        if network_remaining || group_results_remaining || platform.protocol_worker.has_results() {
            let _ = shared.wake_tx.try_send(());
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::yield_now();
        }
        if !platform.dispatcher.has_interactive_queued() {
            platform.context.plugins.maintain();
        }
        return;
    }

    let map_wait_started = Instant::now();
    // Let the renderer finish its frame and retry queued map work on the next pass.
    let Some(mut map_guard) = map.try_write() else {
        record_route_samples(platform, route_samples);
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::sleep(Duration::from_millis(1));
        let _ = shared.wake_tx.try_send(());
        return;
    };
    let map_wait = map_wait_started.elapsed();
    let map_work_started = Instant::now();
    let mut local_restore_work = Duration::ZERO;
    let mut restored_count = 0;
    let mut dispatch_work = Duration::ZERO;
    let queued_before = platform.dispatcher.queued_len();

    let result = (|| {
        let mut result = ControllerResult::unchanged();
        result.ui_changed = auxiliary_restore_changed;
        if has_local_restore && !platform.dispatcher.has_interactive_queued() {
            let restore_started = Instant::now();
            let restore_before = platform.dispatcher.local_restore_remaining();
            let restore_total = platform.dispatcher.local_restore_total();
            if restore_before == restore_total && restore_total > 0 {
                platform
                    .context
                    .network
                    .monitor()
                    .record_cache_restore(restore_total);
            }
            result.merge(platform.dispatcher.restore_local_page(
                &mut map_guard,
                if cache_restore_pending {
                    STARTUP_LOCAL_RESTORE_BUDGET
                } else {
                    LOCAL_RESTORE_BUDGET
                },
                if cache_restore_pending {
                    STARTUP_LOCAL_RESTORE_WORK_BUDGET
                } else {
                    LOCAL_RESTORE_WORK_BUDGET
                },
            )?);
            let monitor = platform.context.network.monitor();
            for item in platform.dispatcher.take_local_restore_events() {
                if item.kind == "pli" {
                    for group_id in &item.groups {
                        platform
                            .cache_transient_watermarks
                            .entry((0, *group_id, item.sender_uid.clone()))
                            .and_modify(|timestamp| *timestamp = (*timestamp).max(item.updated_at))
                            .or_insert(item.updated_at);
                    }
                }
                monitor.record_cache_restore_item(&item);
            }
            let restored =
                restore_before.saturating_sub(platform.dispatcher.local_restore_remaining());
            restored_count = restored;
            if restored > 0 && platform.dispatcher.local_restore_remaining() == 0 {
                monitor.complete_cache_restore(restore_total);
            }
            local_restore_work = restore_started.elapsed();
        }
        if platform.dispatcher.has_queued() {
            let dispatch_started = Instant::now();
            result.merge(platform.dispatcher.process_queued(
                &mut map_guard,
                if cache_restore_pending {
                    STARTUP_DISPATCH_BUDGET
                } else {
                    DISPATCH_BUDGET
                },
                MAP_LOCK_WORK_BUDGET,
            )?);
            dispatch_work = dispatch_started.elapsed();
        }
        if pli_maintenance_due && !platform.dispatcher.has_interactive_queued() {
            *shared.last_pli_maintenance.write() = Instant::now();
            result.merge(platform.dispatcher.tick_pli(&mut map_guard)?);
        }
        if location_maintenance_due && !platform.dispatcher.has_interactive_queued() {
            *shared.last_location_maintenance.write() = Instant::now();
            result.merge(platform.dispatcher.tick_location(&mut map_guard)?);
        }
        if platform.dispatcher.has_pending_display_scale_refresh()
            && !platform.dispatcher.has_interactive_queued()
        {
            let refresh_started = Instant::now();
            result.merge(
                platform.dispatcher.render_display_scale_refresh_step(
                    &mut map_guard,
                    DISPLAY_SCALE_REFRESH_BUDGET,
                )?,
            );
            dispatch_work += refresh_started.elapsed();
        }
        Ok::<_, MapError>(result)
    })();

    let observed_state_changed = match result {
        Ok(result) => {
            if result.map_changed || result.ui_changed {
                map_guard.redraw();
            }
            result.map_changed || result.ui_changed
        }

        Err(err) => {
            log::error!("Runtime dispatcher error: {err}");
            false
        }
    };

    let map_work = map_work_started.elapsed();
    drop(map_guard);
    record_route_samples(platform, route_samples);
    update_snapshot(
        shared,
        RuntimeSnapshotUpdate {
            local_restore_remaining: platform.dispatcher.local_restore_remaining(),
            local_restore_total: platform.dispatcher.local_restore_total(),
            wait_ms: map_wait.as_millis() as u64,
            work_ms: map_work.as_millis() as u64,
            queued: platform.dispatcher.has_queued()
                || platform.dispatcher.has_pending_display_scale_refresh(),
            queued_events: platform.dispatcher.queued_len(),
            persistence: platform.dispatcher.local_persistence_snapshot(),
        },
    );
    if pli_send_due && !platform.dispatcher.has_interactive_queued() {
        platform.dispatcher.flush_pending_pli();
    }
    if map_work >= SLOW_PASS_THRESHOLD {
        log::warn!(
            "Runtime slow map work wait={}ms work={}ms local_restore={}ms restored={} dispatch={}ms queued_before={} queued_after={} queued={}",
            map_wait.as_millis(),
            map_work.as_millis(),
            local_restore_work.as_millis(),
            restored_count,
            dispatch_work.as_millis(),
            queued_before,
            platform.dispatcher.queued_len(),
            platform.dispatcher.has_queued()
        );
    } else if map_wait >= SLOW_PASS_THRESHOLD {
        if shared.started_at.elapsed() < STARTUP_CONTENTION_WINDOW {
            log::debug!(
                "Runtime startup map lock contention wait={}ms queued={}",
                map_wait.as_millis(),
                platform.dispatcher.has_queued()
            );
        } else {
            log::warn!(
                "Runtime map lock contention wait={}ms queued={}",
                map_wait.as_millis(),
                platform.dispatcher.has_queued()
            );
        }
    }
    if !platform.dispatcher.has_interactive_queued() {
        platform.dispatcher.flush_deferred_network();
    }
    platform.observed_state_refresh_pending |= observed_state_changed;
    refresh_plugin_observers_if_idle(platform, &shared.wake_tx);
    if !platform.dispatcher.has_interactive_queued() {
        platform.context.plugins.maintain();
    }

    if network_remaining
        || group_results_remaining
        || platform.protocol_worker.has_results()
        || platform.dispatcher.has_queued()
        || platform.dispatcher.has_local_restore()
        || platform.dispatcher.pli_send_due()
        || platform.dispatcher.has_pending_display_scale_refresh()
    {
        #[cfg(not(target_arch = "wasm32"))]
        if platform.dispatcher.profile_identity_refresh_pending()
            && !platform.dispatcher.has_interactive_queued()
        {
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = shared.wake_tx.try_send(());
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::yield_now();
    }
}

fn refresh_plugin_observers_if_idle(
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

fn drain_network_into_dispatcher(platform: &mut PlatformRuntime, drain_budget: usize) -> bool {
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

fn drain_group_results_into_dispatcher(
    platform: &mut PlatformRuntime,
    replay_barrier_ready: bool,
    drain_budget: usize,
) -> GroupResultDrain {
    let dispatcher = platform.dispatcher.handle();
    let history_active = platform.context.network.replay_status().active;
    let mut results = Vec::with_capacity(drain_budget);
    for _ in 0..drain_budget {
        if platform.dispatcher.has_interactive_queued() {
            break;
        }
        let Some(result) = platform.protocol_worker.try_recv() else {
            break;
        };
        results.push(Some(result));
    }
    let backlog = platform.protocol_worker.has_results();

    let mut latest_transient = HashMap::new();
    let mut coalesced = 0;
    let mut route_samples = Vec::new();
    for index in 0..results.len() {
        let Some(GroupMessageWorkerResult::Application(application)) = results[index].as_ref()
        else {
            continue;
        };
        if application.source.is_archive() {
            let is_chat = application
                .content
                .command
                .as_ref()
                .and_then(|command| command.cmd.as_ref())
                .is_some_and(|command| matches!(command, Cmd::SendChatMessage(_)));
            if !is_chat {
                results[index] = None;
                continue;
            }
        } else {
            // Record route samples before coalescing or expiring map marker updates.
            collect_route_samples(application, &mut route_samples);
        }
        if application.source.is_route_history() {
            results[index] = None;
            continue;
        }
        let expired_pli = application
            .content
            .command
            .as_ref()
            .and_then(|command| command.cmd.as_ref())
            .is_some_and(|command| match command {
                Cmd::UpdatePli(update) => update.location.as_ref().is_none_or(|location| {
                    PliFreshness::at(location.ts, now_ts().seconds.max(0) as u64)
                        == PliFreshness::Expired
                }),
                _ => false,
            });
        if expired_pli {
            if application.source.is_replay() {
                platform.context.network.note_server_history_filtered(
                    &application.envelope.transport_uid,
                    "expired-pli",
                );
            }
            platform
                .context
                .network
                .monitor()
                .mark_discarded(&application.envelope.transport_uid, "expired-pli");
            if application.source.is_replay() {
                results[index] = None;
                coalesced += 1;
                continue;
            }
        }
        let key = application
            .content
            .command
            .as_ref()
            .and_then(|command| command.cmd.as_ref())
            .and_then(|command| match command {
                Cmd::UpdatePli(_) => Some((
                    0_u8,
                    application.group_id,
                    application.sender_device_id.clone(),
                )),
                Cmd::UpdateFeature(update) => update
                    .feature
                    .as_ref()
                    .map(|feature| (1, application.group_id, feature.uid.clone())),
                Cmd::MoveFeature(moved) => Some((1, application.group_id, moved.uid.clone())),
                Cmd::UpdateStream(update) => update
                    .stream
                    .as_ref()
                    .map(|stream| (2, application.group_id, stream.stream_uid.clone())),
                _ => None,
            });
        let Some(key) = key else {
            continue;
        };
        let result_timestamp = results[index]
            .as_ref()
            .map(transient_timestamp)
            .unwrap_or_default();
        if application.source.is_replay()
            && key.0 == 0
            && platform
                .cache_transient_watermarks
                .get(&key)
                .is_some_and(|cached_timestamp| result_timestamp <= *cached_timestamp)
        {
            if let Some(dropped) = results[index].take() {
                mark_superseded_history(platform, &dropped);
            }
            coalesced += 1;
            continue;
        }
        if application.source.is_replay() && !application.source.is_snapshot() {
            if let Some(result) = results[index].take() {
                let (was_coalesced, dropped) =
                    retain_latest_transient(&mut platform.history_transients, key.clone(), result);
                if let Some(dropped) = dropped {
                    mark_superseded_history(platform, &dropped);
                }
                if was_coalesced {
                    coalesced += 1;
                }
            }
            continue;
        }
        if backlog
            && application.source != NetworkIngressSource::Stream
            && !application.source.is_snapshot()
        {
            if let Some(result) = results[index].take() {
                let (was_coalesced, dropped) =
                    retain_latest_transient(&mut platform.pending_transients, key, result);
                if let Some(dropped) = dropped {
                    mark_superseded_history(platform, &dropped);
                }
                if was_coalesced {
                    coalesced += 1;
                }
            }
            continue;
        }
        if let Some(previous) = latest_transient.insert(key.clone(), index) {
            let previous_rank = results[previous]
                .as_ref()
                .map(transient_rank)
                .unwrap_or_default();
            let current_rank = results[index]
                .as_ref()
                .map(transient_rank)
                .unwrap_or_default();
            let dropped = if current_rank >= previous_rank {
                results[previous].take()
            } else {
                let dropped = results[index].take();
                latest_transient.insert(key.clone(), previous);
                dropped
            };
            if let Some(dropped) = dropped {
                mark_superseded_history(platform, &dropped);
            }
            coalesced += 1;
        }
    }
    if coalesced > 0 {
        log::debug!("Runtime coalesced {coalesced} superseded decoded transient updates");
    }
    if !history_active && !backlog {
        for key in latest_transient.keys() {
            platform.pending_transients.remove(key);
        }
        let can_flush_replay = replay_flush_ready(
            platform.context.network.replay_status().active,
            replay_barrier_ready,
            platform.context.network.has_inbound(),
            !platform.deferred_groups.is_empty(),
            platform.protocol_worker.has_results(),
        );
        if platform.history_transients.is_empty() || can_flush_replay {
            let deferred_budget = GROUP_RESULT_DRAIN_BUDGET.saturating_sub(results.len());
            let mut deferred = std::mem::take(&mut platform.pending_transients);
            if can_flush_replay {
                let history_transients = platform.history_transients.drain().collect::<Vec<_>>();
                for (key, result) in history_transients {
                    let (_, dropped) = retain_latest_transient(&mut deferred, key, result);
                    if let Some(dropped) = dropped {
                        mark_superseded_history(platform, &dropped);
                    }
                }
            }
            let mut deferred = deferred.into_iter().collect::<Vec<_>>();
            deferred.sort_by_key(|(key, result)| (transient_rank(result), key.clone()));
            for (index, (key, result)) in deferred.into_iter().enumerate() {
                if index < deferred_budget {
                    results.push(Some(result));
                } else {
                    platform.pending_transients.insert(key, result);
                }
            }
        }
    }

    for result in results.into_iter().flatten() {
        let event = match result {
            GroupMessageWorkerResult::Application(application) => {
                DispatcherEvent::GroupApplication(application)
            }
            GroupMessageWorkerResult::ProfileChanged => DispatcherEvent::ProfileChanged,
            GroupMessageWorkerResult::OutboundCompleted(updates) => {
                DispatcherEvent::OutboundCompleted(updates)
            }
            GroupMessageWorkerResult::PliCompleted { group_id, success } => {
                DispatcherEvent::PliCompleted { group_id, success }
            }
        };
        if !dispatcher.dispatch(event) {
            log::error!("Runtime failed to queue group-message worker result");
        }
    }
    GroupResultDrain {
        remaining: platform.protocol_worker.has_results()
            || (!history_active
                && (!platform.history_transients.is_empty()
                    || !platform.pending_transients.is_empty())),
        route_samples,
    }
}

fn collect_route_samples(
    application: &DecodedGroupApplication,
    samples: &mut Vec<(PliLocationUpdate, map::RoutePointSource)>,
) {
    let Some(command) = application
        .content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    else {
        return;
    };
    let source = match application.source {
        NetworkIngressSource::History
        | NetworkIngressSource::RouteHistory
        | NetworkIngressSource::Snapshot
        | NetworkIngressSource::Archive => map::RoutePointSource::History,
        NetworkIngressSource::Cache => map::RoutePointSource::Cache,
        _ if application.self_sender => map::RoutePointSource::Local,
        _ => map::RoutePointSource::Live,
    };
    let received_at = now_ts().seconds.max(0) as u64;
    if let Cmd::UpdatePli(update) = command {
        let Some(location) = update.location.as_ref() else {
            return;
        };
        samples.push((
            PliLocationUpdate {
                uid: application.sender_device_id.clone(),
                callsign: location.callsign.clone(),
                lat: location.latitude_e7 as f64 / 10_000_000.0,
                lon: location.longitude_e7 as f64 / 10_000_000.0,
                ts: location.ts,
                received_at,
                accuracy: location.accuracy_m,
                speed_mps: location.speed_mps,
                course_degrees: location.course_degrees,
                provider: None,
                elapsed_realtime_ns: None,
                symbol: None,
            },
            source,
        ));
    }
}

fn record_route_samples(
    platform: &PlatformRuntime,
    samples: Vec<(PliLocationUpdate, map::RoutePointSource)>,
) {
    if samples.is_empty() {
        return;
    }
    let map_state = platform.dispatcher.map_state();
    for source in [
        map::RoutePointSource::Local,
        map::RoutePointSource::Live,
        map::RoutePointSource::History,
        map::RoutePointSource::Cache,
    ] {
        let updates = samples
            .iter()
            .filter(|(_, sample_source)| *sample_source == source)
            .map(|(update, _)| update.clone())
            .collect::<Vec<_>>();
        map_state.read().record_routes_with_source(&updates, source);
    }
}

fn transient_timestamp(result: &GroupMessageWorkerResult) -> u64 {
    let GroupMessageWorkerResult::Application(application) = result else {
        return 0;
    };
    application
        .content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
        .and_then(|command| match command {
            Cmd::UpdatePli(update) => update.location.as_ref().map(|location| location.ts),
            _ => None,
        })
        .unwrap_or(application.content.sent_at)
}

fn transient_rank(result: &GroupMessageWorkerResult) -> (u64, u64, u64) {
    let GroupMessageWorkerResult::Application(application) = result else {
        return (0, 0, 0);
    };
    let fix_timestamp = transient_timestamp(result);
    (
        fix_timestamp,
        application.content.sent_at,
        application.sequence,
    )
}

fn replay_flush_ready(
    replay_active: bool,
    barrier_ready: bool,
    inbound_pending: bool,
    deferred_groups_pending: bool,
    worker_results_pending: bool,
) -> bool {
    barrier_ready
        && !replay_active
        && !inbound_pending
        && !deferred_groups_pending
        && !worker_results_pending
}

fn retain_latest_transient(
    transients: &mut HashMap<(u8, GroupId, String), GroupMessageWorkerResult>,
    key: (u8, GroupId, String),
    result: GroupMessageWorkerResult,
) -> (bool, Option<GroupMessageWorkerResult>) {
    use std::collections::hash_map::Entry;

    match transients.entry(key) {
        Entry::Vacant(entry) => {
            entry.insert(result);
            (false, None)
        }
        Entry::Occupied(mut entry) => {
            if transient_rank(&result) >= transient_rank(entry.get()) {
                let previous = entry.insert(result);
                (true, Some(previous))
            } else {
                (true, Some(result))
            }
        }
    }
}

fn mark_superseded_history(platform: &PlatformRuntime, result: &GroupMessageWorkerResult) {
    let GroupMessageWorkerResult::Application(application) = result else {
        return;
    };
    if !application.source.is_replay() {
        return;
    }
    let reason = match application
        .content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    {
        Some(Cmd::UpdatePli(_)) => "superseded-pli",
        Some(Cmd::UpdateFeature(_)) | Some(Cmd::MoveFeature(_)) => "superseded-feature",
        Some(Cmd::UpdateStream(_)) => "superseded-stream",
        _ => "superseded-transient",
    };
    if application.source.is_history() {
        platform
            .context
            .network
            .note_server_history_filtered(&application.envelope.transport_uid, reason);
    }
    platform
        .context
        .network
        .monitor()
        .mark_discarded(&application.envelope.transport_uid, reason);
}

fn should_accept_group_envelope(envelope: &Envelope, receive_groups: &HashSet<GroupId>) -> bool {
    match envelope.body.as_ref() {
        Some(Body::StaticGroup(_)) | Some(Body::Transport(_)) => {
            decode_group_id(&envelope.group_id)
                .is_some_and(|group_id| receive_groups.contains(&group_id))
        }
        _ => true,
    }
}

struct RuntimeSnapshotUpdate {
    local_restore_remaining: usize,
    local_restore_total: usize,
    wait_ms: u64,
    work_ms: u64,
    queued: bool,
    queued_events: usize,
    persistence: LocalPersistenceSnapshot,
}

fn update_snapshot(shared: &RuntimeShared, update: RuntimeSnapshotUpdate) {
    let mut snapshot = shared.snapshot.write();

    snapshot.tick = snapshot.tick.saturating_add(1);
    snapshot.last_tick_ms = shared.started_at.elapsed().as_millis();
    snapshot.local_restore_remaining = update.local_restore_remaining;
    snapshot.local_restore_total = update.local_restore_total;
    snapshot.last_wait_ms = update.wait_ms;
    snapshot.last_work_ms = update.work_ms;
    snapshot.queued = update.queued;
    snapshot.queued_events = update.queued_events;
    snapshot.persistence_pending = update.persistence.pending;
    snapshot.persistence_last_flush_ms = update.persistence.last_flush_ms;
}

#[cfg(test)]
mod tests {
    use super::{
        DecodedGroupApplication, Envelope, GroupId, GroupMessageWorkerResult, HashMap, HashSet,
        NetworkIngressSource, replay_flush_ready, retain_latest_transient,
        should_accept_group_envelope, transient_timestamp,
    };
    use crate::felrax_message::{
        ApplicationContent, Command, PliUpdate, UpdatePli, command::Cmd, envelope::Body,
    };

    #[test]
    fn unknown_group_is_filtered() {
        let group = Envelope {
            group_id: 42_u128.to_be_bytes().to_vec(),
            body: Some(Body::StaticGroup(Default::default())),
            ..Default::default()
        };

        assert!(!should_accept_group_envelope(&group, &HashSet::new()));
    }

    #[test]
    fn replay_pli_batches_retain_only_the_latest_position_per_group_and_sender() {
        let mut transients = HashMap::new();
        let key = (0, 7, "device-a".to_owned());
        let result = |group_id: GroupId, sender: &str, timestamp: u64, sequence: u64| {
            GroupMessageWorkerResult::Application(Box::new(DecodedGroupApplication {
                envelope: Envelope::default(),
                group_id,
                group_name: "test".to_owned(),
                content: ApplicationContent {
                    sent_at: timestamp,
                    command: Some(Command {
                        cmd: Some(Cmd::UpdatePli(UpdatePli {
                            location: Some(PliUpdate {
                                ts: timestamp,
                                ..Default::default()
                            }),
                        })),
                    }),
                },
                sequence,
                sender_device_id: sender.to_owned(),
                sender_public_key: [0; 32],
                self_sender: false,
                member_activity_changed: false,
                transport_size: 0,
                source: NetworkIngressSource::History,
            }))
        };

        retain_latest_transient(&mut transients, key.clone(), result(7, "device-a", 100, 1));
        retain_latest_transient(&mut transients, key.clone(), result(7, "device-a", 300, 3));
        retain_latest_transient(&mut transients, key.clone(), result(7, "device-a", 200, 2));
        retain_latest_transient(
            &mut transients,
            (0, 8, "device-a".to_owned()),
            result(8, "device-a", 250, 4),
        );

        assert_eq!(transients.len(), 2);
        assert_eq!(transient_timestamp(transients.get(&key).unwrap()), 300);
        assert_eq!(
            transient_timestamp(transients.get(&(0, 8, "device-a".to_owned())).unwrap()),
            250
        );
    }

    #[test]
    fn replay_pli_flush_waits_for_inbound_worker_and_barrier_completion() {
        assert!(replay_flush_ready(false, true, false, false, false));
        assert!(!replay_flush_ready(true, true, false, false, false));
        assert!(!replay_flush_ready(false, false, false, false, false));
        assert!(!replay_flush_ready(false, true, true, false, false));
        assert!(!replay_flush_ready(false, true, false, true, false));
        assert!(!replay_flush_ready(false, true, false, false, true));
    }

    #[test]
    fn replay_sources_include_cached_snapshot_and_history_data() {
        assert!(NetworkIngressSource::History.is_replay());
        assert!(NetworkIngressSource::Snapshot.is_replay());
        assert!(NetworkIngressSource::Cache.is_replay());
        assert!(!NetworkIngressSource::Stream.is_replay());
    }
}
