use super::RuntimeShared;
use crate::{dispatcher::DispatcherEvent, platform::PlatformRuntime};
use galileo::SharedMap;
use log::{error, trace};
use std::time::Duration;
use web_time::Instant;

const PLI_MAINTENANCE_INTERVAL: Duration = Duration::from_secs(30);

pub(crate) fn process_runtime_once(
    platform: &mut PlatformRuntime,
    map: &SharedMap,
    shared: &RuntimeShared,
) {
    drain_network_into_dispatcher(platform);

    let maintenance_due = {
        let last = *shared.last_pli_maintenance.read();
        if last.elapsed() >= PLI_MAINTENANCE_INTERVAL {
            *shared.last_pli_maintenance.write() = Instant::now();
            true
        } else {
            false
        }
    };
    let has_queued = platform.dispatcher.has_queued();
    if !has_queued && !maintenance_due {
        return;
    }

    let mut map_guard = map.write();

    let result = (|| {
        let mut result = crate::map::ControllerResult::unchanged();
        if has_queued {
            result.merge(platform.dispatcher.process_queued(&mut *map_guard)?);
        }
        if maintenance_due {
            result.merge(platform.dispatcher.tick_pli(&mut *map_guard)?);
        }
        Ok::<_, crate::map::MapError>(result)
    })();

    match result {
        Ok(result) => {
            if result.map_changed || result.ui_changed {
                map_guard.redraw();
                update_snapshot(shared);
            }
        }

        Err(err) => {
            error!("Runtime dispatcher error: {err}");
        }
    }
}

fn drain_network_into_dispatcher(platform: &mut PlatformRuntime) {
    let dispatcher = platform.dispatcher.handle();

    while let Some(env) = platform.context.network.try_recv_inbound() {
        trace!(
            "runtime draining network uid={} group={} body={:?}",
            env.uid,
            env.group,
            env.body.as_ref()
        );

        dispatcher.dispatch(DispatcherEvent::Network(env));
    }
}

fn update_snapshot(shared: &RuntimeShared) {
    let mut snapshot = shared.snapshot.write();

    snapshot.tick = snapshot.tick.saturating_add(1);
    snapshot.last_tick_ms = shared.started_at.elapsed().as_millis();
}
