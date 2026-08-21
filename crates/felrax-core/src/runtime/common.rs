use super::RuntimeShared;
use crate::diagnostics::short_binary_id;
use crate::felrax_message::envelope::Body;
use crate::map::{ControllerResult, MapError};
use crate::{dispatcher::DispatcherEvent, platform::PlatformRuntime};
use galileo::SharedMap;
use web_time::Duration;
use web_time::Instant;

const PLI_MAINTENANCE_INTERVAL: Duration = Duration::from_secs(30);
const LOCATION_MAINTENANCE_INTERVAL: Duration = Duration::from_secs(1);
const NETWORK_DRAIN_BUDGET: usize = 200;
const DISPATCH_BUDGET: usize = 200;
const LOCAL_RESTORE_BUDGET: usize = 200;
const MAP_LOCK_WORK_BUDGET: Duration = Duration::from_millis(8);

pub(crate) fn process_runtime_once(
    platform: &mut PlatformRuntime,
    map: &SharedMap,
    shared: &RuntimeShared,
) {
    platform.context.plugins.maintain();
    let network_remaining = drain_network_into_dispatcher(platform);
    platform.dispatcher.poll_local_restore();

    let pli_maintenance_due = {
        let last = *shared.last_pli_maintenance.read();
        if last.elapsed() >= PLI_MAINTENANCE_INTERVAL {
            *shared.last_pli_maintenance.write() = Instant::now();
            true
        } else {
            false
        }
    };
    let location_maintenance_due = platform.dispatcher.has_manual_location() && {
        let last = *shared.last_location_maintenance.read();
        if last.elapsed() >= LOCATION_MAINTENANCE_INTERVAL {
            *shared.last_location_maintenance.write() = Instant::now();
            true
        } else {
            false
        }
    };
    let has_queued = platform.dispatcher.has_queued();
    let has_local_restore = platform.dispatcher.has_local_restore();
    if !has_queued && !has_local_restore && !pli_maintenance_due && !location_maintenance_due {
        return;
    }

    let mut map_guard = map.write();

    let result = (|| {
        let mut result = ControllerResult::unchanged();
        if has_local_restore {
            result.merge(platform.dispatcher.restore_local_page(
                &mut *map_guard,
                LOCAL_RESTORE_BUDGET,
                MAP_LOCK_WORK_BUDGET,
            )?);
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
            result.merge(platform.dispatcher.tick_manual_location(&mut *map_guard)?);
        }
        Ok::<_, MapError>(result)
    })();

    let observed_state_changed = match result {
        Ok(result) => {
            if result.map_changed || result.ui_changed {
                map_guard.redraw();
                update_snapshot(shared, platform.dispatcher.local_restore_remaining());
            }
            result.map_changed || result.ui_changed
        }

        Err(err) => {
            log::error!("Runtime dispatcher error: {err}");
            false
        }
    };

    drop(map_guard);
    if observed_state_changed {
        platform.context.plugins.refresh_observed_state();
    }

    if network_remaining
        || platform.dispatcher.has_queued()
        || platform.dispatcher.has_local_restore()
    {
        let _ = shared.wake_tx.try_send(());
    }
}

fn drain_network_into_dispatcher(platform: &mut PlatformRuntime) -> bool {
    let dispatcher = platform.dispatcher.handle();

    for _ in 0..NETWORK_DRAIN_BUDGET {
        let Some(env) = platform.context.network.try_recv_inbound() else {
            break;
        };
        log::trace!(
            "Runtime draining network message={} body={}",
            short_binary_id(&env.transport_uid),
            match env.body.as_ref() {
                Some(Body::Mls(_)) => "mls",
                Some(Body::ReplayStatus(_)) => "replay-status",
                Some(Body::Discovery(_)) => "discovery",
                Some(Body::Ack(_)) => "ack",
                None => "none",
            }
        );

        dispatcher.dispatch(DispatcherEvent::Network(env));
    }
    platform.context.network.has_inbound()
}

fn update_snapshot(shared: &RuntimeShared, local_restore_remaining: usize) {
    let mut snapshot = shared.snapshot.write();

    snapshot.tick = snapshot.tick.saturating_add(1);
    snapshot.last_tick_ms = shared.started_at.elapsed().as_millis();
    snapshot.local_restore_remaining = local_restore_remaining;
}
