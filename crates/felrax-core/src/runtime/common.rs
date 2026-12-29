//! Shared runtime behavior used by native and WebAssembly hosts.

mod draining;
mod group_results;

use super::RuntimeShared;
use crate::diagnostics::short_binary_id;
use crate::group::{GroupId, decode_group_id, discovery};
use crate::map;
use crate::map::{ControllerResult, LocalPersistenceSnapshot, MapError, PliLocationUpdate};
use crate::network::{bus::InboundEnvelope, monitor::NetworkIngressSource};
use crate::platform::{DeferredGroupEnvelope, PlatformRuntime};
use crate::profile::wire_device_id_from_public_key;
use crate::time::now_ts;
use draining::{drain_network_into_dispatcher, refresh_plugin_observers_if_idle};
use galileo::SharedMap;
use group_results::{drain_group_results_into_dispatcher, record_route_samples};
use web_time::Duration;
use web_time::Instant;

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
const TASK_ARRIVAL_CHECK_INTERVAL: Duration = Duration::from_secs(1);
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

    if shared.last_task_arrival_check.read().elapsed() >= TASK_ARRIVAL_CHECK_INTERVAL {
        *shared.last_task_arrival_check.write() = Instant::now();
        if !platform.context.profile_store.is_hosted_view() {
            crate::tasks::check_arrivals(
                &platform.context.profile,
                &platform.dispatcher.map_state(),
                &platform.dispatcher.handle(),
                &mut shared.task_arrivals.lock(),
                now_ts().seconds.max(0) as u64,
            );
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
    use super::group_results::{
        replay_flush_ready, retain_latest_transient, should_accept_group_envelope,
        transient_timestamp,
    };
    use super::{GroupId, NetworkIngressSource};
    use crate::felrax_message::Envelope;
    use crate::felrax_message::{
        ApplicationContent, Command, PliUpdate, UpdatePli, command::Cmd, envelope::Body,
    };
    use crate::network::protocol_worker::{DecodedGroupApplication, GroupMessageWorkerResult};
    use std::collections::{HashMap, HashSet};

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
