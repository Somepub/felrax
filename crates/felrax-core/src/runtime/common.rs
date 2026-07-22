use super::RuntimeShared;
use crate::{dispatcher::DispatcherEvent, platform::PlatformRuntime};
use galileo::SharedMap;
use log::{error, trace};

pub(crate) fn process_runtime_once(
    platform: &mut PlatformRuntime,
    map: &SharedMap,
    shared: &RuntimeShared,
) {
    drain_network_into_dispatcher(platform);

    if !platform.dispatcher.has_queued() {
        return;
    }

    let mut map_guard = map.write();

    match platform.dispatcher.process_queued(&mut *map_guard) {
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
