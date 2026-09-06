use super::{RuntimeCommand, RuntimeHandle, RuntimeShared, RuntimeSnapshot};
use crate::{platform::PlatformRuntime, runtime::common::process_runtime_once};
use galileo::{Map, SharedMap};
use parking_lot::RwLock;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use web_time::Instant;

#[derive(Debug, Clone)]
pub struct RuntimeOptions {
    pub thread_name: String,
    pub idle_tick: Duration,
}

impl RuntimeOptions {
    pub fn desktop() -> Self {
        Self {
            thread_name: "felrax-runtime".to_owned(),
            idle_tick: Duration::from_millis(250),
        }
    }

    pub fn android() -> Self {
        Self {
            thread_name: "felrax-android-runtime".to_owned(),
            idle_tick: Duration::from_millis(500),
        }
    }
}

pub struct RuntimeHost;

impl RuntimeHost {
    pub fn start(
        options: RuntimeOptions,
        mut platform: PlatformRuntime,
        map: Map,
    ) -> Result<RuntimeHandle, String> {
        let map = map.into_shared();

        {
            let mut map_guard = map.write();

            platform
                .dispatcher
                .initialize(&mut *map_guard)
                .map_err(|err| format!("Failed to initialize dispatcher: {err}"))?;
        }

        let (command_tx, command_rx) = crossbeam_channel::unbounded::<RuntimeCommand>();
        let (wake_tx, wake_rx) = crossbeam_channel::bounded::<()>(1);

        let dispatcher_handle = platform.dispatcher.handle();
        dispatcher_handle.set_runtime_waker(wake_tx.clone());
        platform
            .protocol_worker
            .handle()
            .set_runtime_waker(wake_tx.clone());

        {
            let wake_tx = wake_tx.clone();

            platform.context.network.set_wake_hook(move || {
                let _ = wake_tx.try_send(());
            });
        }

        let map_state = platform.dispatcher.map_state();
        let renderer = platform.dispatcher.renderer();
        let profile = platform.dispatcher.profile();
        let context = platform.context.clone();

        let snapshot = Arc::new(RwLock::new(RuntimeSnapshot::default()));
        let running = Arc::new(AtomicBool::new(true));

        let shared = RuntimeShared {
            command_rx,
            wake_rx,
            wake_tx: wake_tx.clone(),
            snapshot: snapshot.clone(),
            running: running.clone(),
            started_at: Instant::now(),
            last_pli_maintenance: RwLock::new(Instant::now()),
            last_location_maintenance: RwLock::new(Instant::now()),
        };

        let map_for_thread = map.clone();
        let thread_name = options.thread_name.clone();
        if platform.dispatcher.has_local_restore() {
            let _ = wake_tx.try_send(());
        }

        thread::Builder::new()
            .name(options.thread_name)
            .spawn(move || {
                run_runtime_loop(
                    thread_name,
                    options.idle_tick,
                    platform,
                    map_for_thread,
                    shared,
                );
            })
            .map_err(|err| format!("Failed to spawn runtime thread: {err}"))?;

        Ok(RuntimeHandle {
            command_tx,
            wake_tx,
            snapshot,
            running,
            map,
            dispatcher: dispatcher_handle,
            map_state,
            renderer,
            profile,
            context,
        })
    }
}

fn run_runtime_loop(
    thread_name: String,
    idle_tick: Duration,
    mut platform: PlatformRuntime,
    map: SharedMap,
    shared: RuntimeShared,
) {
    log::debug!("{thread_name} started");

    while shared.running.load(Ordering::SeqCst) {
        crossbeam_channel::select! {
            recv(shared.command_rx) -> command => {
                match command {
                    Ok(RuntimeCommand::Stop) => {
                        shared.running.store(false, Ordering::SeqCst);
                        break;
                    }

                    Err(_) => {
                        shared.running.store(false, Ordering::SeqCst);
                        break;
                    }
                }
            }

            recv(shared.wake_rx) -> _ => {
                process_runtime_once(&mut platform, &map, &shared);
            }

            default(idle_tick) => {
                process_runtime_once(&mut platform, &map, &shared);
            }
        }
    }

    platform.protocol_worker.shutdown();
    log::debug!("{thread_name} stopped");
}
