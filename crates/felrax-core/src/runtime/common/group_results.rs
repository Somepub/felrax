use super::{
    GROUP_RESULT_DRAIN_BUDGET, GroupId, GroupResultDrain, NetworkIngressSource, PlatformRuntime,
    decode_group_id, now_ts,
};
use crate::dispatcher::DispatcherEvent;
use crate::felrax_message::{Envelope, command::Cmd, envelope::Body};
use crate::map;
use crate::map::{PliFreshness, PliLocationUpdate};
use crate::network::protocol_worker::{DecodedGroupApplication, GroupMessageWorkerResult};
use std::collections::{HashMap, HashSet};

pub(super) fn drain_group_results_into_dispatcher(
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

pub(super) fn record_route_samples(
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

pub(super) fn transient_timestamp(result: &GroupMessageWorkerResult) -> u64 {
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

pub(super) fn replay_flush_ready(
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

pub(super) fn retain_latest_transient(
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

pub(super) fn should_accept_group_envelope(
    envelope: &Envelope,
    receive_groups: &HashSet<GroupId>,
) -> bool {
    match envelope.body.as_ref() {
        Some(Body::StaticGroup(_)) | Some(Body::Transport(_)) => {
            decode_group_id(&envelope.group_id)
                .is_some_and(|group_id| receive_groups.contains(&group_id))
        }
        _ => true,
    }
}
