use super::RuntimeShared;
use crate::diagnostics::short_binary_id;
use crate::felrax_message::{Envelope, MlsMessageKind, command::Cmd, envelope::Body};
use crate::group::{GroupId, decode_group_id, mls};
use crate::map::{
    ControllerResult, LocalPersistenceSnapshot, MapError, PliFreshness, PliLocationUpdate,
};
use crate::network::{
    bus::InboundEnvelope,
    monitor::NetworkIngressSource,
    protocol_worker::{DecodedGroupApplication, GroupMessageWorkerResult},
};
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
const LOCAL_RESTORE_BUDGET: usize = 64;

#[cfg(target_arch = "wasm32")]
const LOCAL_RESTORE_BUDGET: usize = 16;

#[cfg(not(target_arch = "wasm32"))]
const MAP_LOCK_WORK_BUDGET: Duration = Duration::from_millis(8);

#[cfg(target_arch = "wasm32")]
const MAP_LOCK_WORK_BUDGET: Duration = Duration::from_millis(2);

const PLI_MAINTENANCE_INTERVAL: Duration = Duration::from_secs(30);
const SLOW_PASS_THRESHOLD: Duration = Duration::from_millis(100);
const STARTUP_CONTENTION_WINDOW: Duration = Duration::from_secs(5);
const DEFERRED_GROUP_TIMEOUT: Duration = Duration::from_secs(30);
const DEFERRED_GROUP_CAPACITY: usize = 4096;

pub(crate) fn process_runtime_once(
    platform: &mut PlatformRuntime,
    map: &SharedMap,
    shared: &RuntimeShared,
) {
    platform.context.plugins.maintain();
    platform.protocol_worker.pump();
    platform.dispatcher.poll_local_restore();
    for (group_id, sender_uid, timestamp) in platform.dispatcher.take_local_restore_watermarks() {
        platform
            .cache_transient_watermarks
            .entry((0, group_id, sender_uid))
            .and_modify(|cached| *cached = (*cached).max(timestamp))
            .or_insert(timestamp);
    }
    let network_remaining = drain_network_into_dispatcher(platform);
    let mut group_results_remaining = drain_group_results_into_dispatcher(platform);
    let checkpoint_ready = if platform.context.network.has_pending_server_checkpoints()
        && !platform.context.network.has_inbound()
        && platform.deferred_groups.is_empty()
        && !platform.context.network.replay_status().active
    {
        let ready = platform.protocol_worker.poll_barrier();
        group_results_remaining |= drain_group_results_into_dispatcher(platform);
        ready
    } else {
        false
    };
    platform.dispatcher.flush_local_store();
    let replay_idle = !platform.context.network.has_inbound()
        && platform.deferred_groups.is_empty()
        && !platform.protocol_worker.has_results()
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
        if last.elapsed() >= PLI_MAINTENANCE_INTERVAL {
            *shared.last_pli_maintenance.write() = Instant::now();
            true
        } else {
            false
        }
    };
    let location_interval = Duration::from_secs(
        platform
            .context
            .profile
            .read()
            .settings
            .location_interval_seconds()
            .max(1) as u64,
    );
    let location_maintenance_due = platform.dispatcher.has_location() && {
        let last = *shared.last_location_maintenance.read();
        if last.elapsed() >= location_interval {
            *shared.last_location_maintenance.write() = Instant::now();
            true
        } else {
            false
        }
    };
    let pli_send_due = platform.dispatcher.pli_send_due();
    let route_history_upload_due = platform.dispatcher.route_history_upload_due();
    let has_queued = platform.dispatcher.has_queued();
    let has_local_restore = platform.dispatcher.has_local_restore();
    if !has_queued
        && !has_local_restore
        && !pli_maintenance_due
        && !location_maintenance_due
        && !pli_send_due
        && !route_history_upload_due
    {
        if network_remaining || group_results_remaining || platform.protocol_worker.has_results() {
            let _ = shared.wake_tx.try_send(());
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::yield_now();
        }
        return;
    }

    let map_wait_started = Instant::now();
    let mut map_guard = map.write();
    let map_wait = map_wait_started.elapsed();
    let map_work_started = Instant::now();

    let result = (|| {
        let mut result = ControllerResult::unchanged();
        if has_local_restore {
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
                &mut *map_guard,
                LOCAL_RESTORE_BUDGET,
                MAP_LOCK_WORK_BUDGET,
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
            if restored > 0 && platform.dispatcher.local_restore_remaining() == 0 {
                monitor.complete_cache_restore(restore_total);
            }
        }
        if has_queued {
            result.merge(platform.dispatcher.process_queued(
                &mut *map_guard,
                DISPATCH_BUDGET,
                MAP_LOCK_WORK_BUDGET,
            )?);
        }
        if pli_maintenance_due {
            result.merge(platform.dispatcher.tick_pli(&mut *map_guard)?);
        }
        if location_maintenance_due {
            result.merge(platform.dispatcher.tick_location(&mut *map_guard)?);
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
    update_snapshot(
        shared,
        platform.dispatcher.local_restore_remaining(),
        platform.dispatcher.local_restore_total(),
        map_wait.as_millis() as u64,
        map_work.as_millis() as u64,
        platform.dispatcher.has_queued(),
        platform.dispatcher.queued_len(),
        platform.dispatcher.local_persistence_snapshot(),
    );
    if pli_send_due {
        platform.dispatcher.flush_pending_pli();
    }
    let route_history_sent = platform.dispatcher.flush_pending_route_history();
    if map_work >= SLOW_PASS_THRESHOLD {
        log::warn!(
            "Runtime slow map work wait={}ms work={}ms queued={}",
            map_wait.as_millis(),
            map_work.as_millis(),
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
    platform.dispatcher.flush_deferred_network();
    if observed_state_changed {
        platform.context.plugins.refresh_observed_state();
    }

    if network_remaining
        || group_results_remaining
        || platform.protocol_worker.has_results()
        || platform.dispatcher.has_queued()
        || platform.dispatcher.has_local_restore()
        || platform.dispatcher.pli_send_due()
        || route_history_sent > 0
        || platform.dispatcher.route_history_upload_due()
    {
        let _ = shared.wake_tx.try_send(());
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::yield_now();
    }
}

fn drain_network_into_dispatcher(platform: &mut PlatformRuntime) -> bool {
    let dispatcher = platform.dispatcher.handle();
    let profile = platform.dispatcher.profile();
    let profile = profile.read();
    let known_groups = profile
        .groups
        .entries
        .values()
        .map(|group| group.id)
        .collect::<HashSet<_>>();
    let receive_groups = profile
        .groups
        .active_receive_groups()
        .into_iter()
        .collect::<HashSet<_>>();
    drop(profile);

    for iteration in 0..NETWORK_DRAIN_BUDGET {
        let mut deferred = || {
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
        if matches!(
            env.body,
            Some(Body::Mls(_)) | Some(Body::StaticGroup(_)) | Some(Body::Transport(_))
        ) && !should_accept_group_envelope(&env, &known_groups, &receive_groups)
        {
            if source.is_route_history() {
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
                platform
                    .context
                    .network
                    .note_server_history_filtered(&env.transport_uid, "deferred-queue-full");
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
                .note_server_history_filtered(&env.transport_uid, "unknown-or-disabled-group");
            platform
                .context
                .network
                .monitor()
                .mark_discarded(&env.transport_uid, "unknown-or-disabled-group");
            log::debug!(
                "Runtime dropped group message={} group={} source={} reason=unknown-or-disabled-group timeout={}s",
                short_binary_id(&env.transport_uid),
                short_binary_id(&env.group_id),
                source.wire_name(),
                DEFERRED_GROUP_TIMEOUT.as_secs(),
            );
            continue;
        }
        if matches!(env.body, Some(Body::Discovery(_))) {
            if !dispatcher.dispatch(DispatcherEvent::NetworkControl(env)) {
                log::error!("Runtime failed to queue discovery message");
            }
            continue;
        }
        if matches!(
            env.body,
            Some(Body::Mls(_) | Body::StaticGroup(_) | Body::Transport(_))
        ) {
            if !platform
                .protocol_worker
                .handle()
                .submit_inbound(env.clone(), source.clone())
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
                Some(Body::Mls(_)) => "mls",
                Some(Body::ReplayStatus(_)) => "replay-status",
                Some(Body::Discovery(_)) => "discovery",
                Some(Body::Ack(_)) => "ack",
                Some(Body::StaticGroup(_)) => "static-group",
                Some(Body::Transport(_)) => "transport",
                None => "none",
            }
        );

        dispatcher.dispatch(DispatcherEvent::NetworkControl(env));
    }
    platform.context.network.has_inbound() || !platform.deferred_groups.is_empty()
}

fn drain_group_results_into_dispatcher(platform: &mut PlatformRuntime) -> bool {
    let dispatcher = platform.dispatcher.handle();
    let history_active = platform.context.network.replay_status().active;
    let mut results = Vec::with_capacity(GROUP_RESULT_DRAIN_BUDGET);
    for _ in 0..GROUP_RESULT_DRAIN_BUDGET {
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
            if application.source.is_history() {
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
            if application.source.is_history() {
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
        if application.source.is_history()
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
        if history_active && !application.source.is_snapshot() {
            if let Some(result) = results[index].take() {
                let (was_coalesced, dropped) =
                    retain_latest_transient(&mut platform.history_transients, key, result);
                if let Some(dropped) = dropped {
                    mark_superseded_history(platform, &dropped);
                }
                if was_coalesced {
                    coalesced += 1;
                }
            }
            continue;
        }
        if backlog {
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
    record_route_samples(platform, route_samples);
    if coalesced > 0 {
        log::debug!("Runtime coalesced {coalesced} superseded decoded transient updates");
    }

    if !history_active && !backlog {
        for key in latest_transient.keys() {
            platform.pending_transients.remove(key);
        }
        let mut deferred = platform
            .history_transients
            .drain()
            .chain(platform.pending_transients.drain())
            .map(|(_, result)| result)
            .collect::<Vec<_>>();
        deferred.sort_by_key(transient_timestamp);
        results.extend(deferred.into_iter().map(Some));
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
    platform.protocol_worker.has_results()
}

fn collect_route_samples(
    application: &DecodedGroupApplication,
    samples: &mut Vec<(PliLocationUpdate, crate::map::RoutePointSource)>,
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
        | NetworkIngressSource::Archive => crate::map::RoutePointSource::History,
        NetworkIngressSource::Cache => crate::map::RoutePointSource::Cache,
        _ if application.self_sender => crate::map::RoutePointSource::Local,
        _ => crate::map::RoutePointSource::Live,
    };
    let received_at = now_ts().seconds.max(0) as u64;
    match command {
        Cmd::UpdatePli(update) => {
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
                    provider: (!location.provider.is_empty()).then(|| location.provider.clone()),
                    elapsed_realtime_ns: (location.elapsed_realtime_ns > 0)
                        .then_some(location.elapsed_realtime_ns),
                },
                source,
            ));
        }
        Cmd::TrackHistoryBatch(batch) => {
            let updates = batch
                .locations
                .iter()
                .filter_map(|location| {
                    let lat = location.latitude_e7 as f64 / 10_000_000.0;
                    let lon = location.longitude_e7 as f64 / 10_000_000.0;
                    (lat.is_finite()
                        && lon.is_finite()
                        && (-90.0..=90.0).contains(&lat)
                        && (-180.0..=180.0).contains(&lon)
                        && location.ts > 0)
                        .then(|| PliLocationUpdate {
                            uid: application.sender_device_id.clone(),
                            callsign: if location.callsign.is_empty() {
                                application.sender_device_id.chars().take(10).collect()
                            } else {
                                location.callsign.clone()
                            },
                            lat,
                            lon,
                            ts: location.ts,
                            received_at,
                            accuracy: location.accuracy_m,
                            speed_mps: location.speed_mps,
                            provider: (!location.provider.is_empty())
                                .then(|| location.provider.clone()),
                            elapsed_realtime_ns: (location.elapsed_realtime_ns > 0)
                                .then_some(location.elapsed_realtime_ns),
                        })
                })
                .collect::<Vec<_>>();
            samples.extend(updates.into_iter().map(|update| (update, source)));
        }
        _ => {}
    }
}

fn record_route_samples(
    platform: &PlatformRuntime,
    samples: Vec<(PliLocationUpdate, crate::map::RoutePointSource)>,
) {
    if samples.is_empty() {
        return;
    }
    let map_state = platform.dispatcher.map_state();
    for source in [
        crate::map::RoutePointSource::Local,
        crate::map::RoutePointSource::Live,
        crate::map::RoutePointSource::History,
        crate::map::RoutePointSource::Cache,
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
        application.content.sequence,
    )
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
    if !application.source.is_history() {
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
    platform
        .context
        .network
        .note_server_history_filtered(&application.envelope.transport_uid, reason);
    platform
        .context
        .network
        .monitor()
        .mark_discarded(&application.envelope.transport_uid, reason);
}

fn should_accept_group_envelope(
    envelope: &Envelope,
    known_groups: &HashSet<GroupId>,
    receive_groups: &HashSet<GroupId>,
) -> bool {
    match envelope.body.as_ref() {
        Some(Body::Mls(payload)) => {
            let kind =
                MlsMessageKind::try_from(payload.kind).unwrap_or(MlsMessageKind::Unspecified);
            let group_id = decode_group_id(&envelope.group_id)
                .or_else(|| mls::message_group_id(&payload.message).ok());
            let Some(group_id) = group_id else {
                return false;
            };
            match kind {
                MlsMessageKind::MlsApplication => receive_groups.contains(&group_id),
                MlsMessageKind::MlsCommit => known_groups.contains(&group_id),
                _ => false,
            }
        }
        Some(Body::StaticGroup(_)) | Some(Body::Transport(_)) => {
            decode_group_id(&envelope.group_id)
                .is_some_and(|group_id| receive_groups.contains(&group_id))
        }
        _ => true,
    }
}

fn update_snapshot(
    shared: &RuntimeShared,
    local_restore_remaining: usize,
    local_restore_total: usize,
    wait_ms: u64,
    work_ms: u64,
    queued: bool,
    queued_events: usize,
    persistence: LocalPersistenceSnapshot,
) {
    let mut snapshot = shared.snapshot.write();

    snapshot.tick = snapshot.tick.saturating_add(1);
    snapshot.last_tick_ms = shared.started_at.elapsed().as_millis();
    snapshot.local_restore_remaining = local_restore_remaining;
    snapshot.local_restore_total = local_restore_total;
    snapshot.last_wait_ms = wait_ms;
    snapshot.last_work_ms = work_ms;
    snapshot.queued = queued;
    snapshot.queued_events = queued_events;
    snapshot.persistence_pending = persistence.pending;
    snapshot.persistence_last_flush_ms = persistence.last_flush_ms;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::EnvelopeBuilder;
    #[cfg(feature = "mls")]
    use crate::profile::Identity;

    #[test]
    #[cfg(feature = "mls")]
    fn application_is_filtered_before_dispatch_by_receive_group() {
        let group_id = 42;
        let mut identity = Identity::generate();
        mls::create_group(&mut identity, group_id).unwrap();
        let encrypted =
            mls::encrypt_application_message(&mut identity, group_id, b"payload").unwrap();
        let envelope = EnvelopeBuilder::mls(group_id, MlsMessageKind::MlsApplication, 0, encrypted);
        let known = HashSet::from([group_id]);

        assert!(!should_accept_group_envelope(
            &envelope,
            &known,
            &HashSet::new()
        ));
        assert!(should_accept_group_envelope(
            &envelope,
            &known,
            &HashSet::from([group_id])
        ));
    }

    #[test]
    fn unknown_commit_is_filtered() {
        let known = HashSet::new();
        let commit = EnvelopeBuilder::mls(42, MlsMessageKind::MlsCommit, 1, vec![1]);

        assert!(!should_accept_group_envelope(
            &commit,
            &known,
            &HashSet::new()
        ));
    }
}
