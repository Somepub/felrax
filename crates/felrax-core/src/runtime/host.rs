//! Native host runtime integration.

use super::{RuntimeCommand, RuntimeHandle, RuntimeShared, RuntimeSnapshot};
use crate::{
    group::GroupProtocol, platform::PlatformRuntime, runtime::common::process_runtime_once,
};
use crate::{servers, tak};
use galileo::{Map, SharedMap};
use parking_lot::{Mutex, RwLock};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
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

#[derive(Debug, Clone, Copy)]
pub struct HostRuntimeSettings {
    pub gps: bool,
    pub default_protocol: GroupProtocol,
}

impl HostRuntimeSettings {
    pub const fn new(default_protocol: GroupProtocol) -> Self {
        Self {
            gps: true,
            default_protocol,
        }
    }

    pub fn from_code(protocol: u32) -> Result<Self, String> {
        let protocol = GroupProtocol::from_code(protocol)
            .ok_or_else(|| format!("unsupported Felrax group protocol code {protocol}"))?;
        if !protocol.is_available() {
            return Err(format!(
                "Felrax group protocol {} is not compiled in",
                protocol.label()
            ));
        }
        Ok(Self::new(protocol))
    }

    pub fn from_environment(default_protocol: GroupProtocol) -> Result<Self, String> {
        let mut settings = Self::from_code(default_protocol.code())?;
        settings.gps = std::env::var("FELRAX_GPS")
            .ok()
            .map(|value| {
                value
                    .parse::<bool>()
                    .map_err(|error| format!("invalid FELRAX_GPS: {error}"))
            })
            .transpose()?
            .unwrap_or(true);
        Ok(settings)
    }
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
                .initialize(&mut map_guard)
                .map_err(|err| format!("Failed to initialize dispatcher: {err}"))?;
        }

        let (command_tx, command_rx) = crossbeam_channel::unbounded::<RuntimeCommand>();
        let (wake_tx, wake_rx) = crossbeam_channel::bounded::<()>(1);

        platform.dispatcher.set_runtime_waker(wake_tx.clone());
        let dispatcher_handle = platform.dispatcher.handle();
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
        let map_selection_ui = map_state.read().selection_ui_handles();
        let renderer = platform.dispatcher.renderer();
        let profile = platform.dispatcher.profile();
        let context = platform.context.clone();
        let tak_data_dir = context.profile_store.data_dir();
        let tak_servers = Arc::new(tak::TakServerManager::start(
            profile.clone(),
            dispatcher_handle.clone(),
            tak_data_dir,
        ));
        let replay_cache_enabled = profile.read().settings.server_replay_cache_enabled;
        if !replay_cache_enabled {
            log::info!("Server replay cache disabled; history will start from cursor zero");
        }
        let felrax_servers = Arc::new(servers::FelraxServerManager::start(
            profile.clone(),
            context.network.clone(),
            Some(context.map_checkpoints.clone()),
            replay_cache_enabled,
        ));
        platform
            .dispatcher
            .set_tak_forwarder(tak_servers.outbound_sender());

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

        let worker = thread::Builder::new()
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
            tak_servers,
            felrax_servers,
            map_state,
            map_selection_ui,
            renderer,
            profile,
            context,
            worker: Arc::new(Mutex::new(Some(worker))),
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
                if !process_runtime_once_safely(&mut platform, &map, &shared, &thread_name) {
                    shared.running.store(false, Ordering::SeqCst);
                    break;
                }
            }

            default(idle_tick) => {
                if !process_runtime_once_safely(&mut platform, &map, &shared, &thread_name) {
                    shared.running.store(false, Ordering::SeqCst);
                    break;
                }
            }
        }
    }

    platform.protocol_worker.shutdown();
    log::debug!("{thread_name} stopped");
}

fn process_runtime_once_safely(
    platform: &mut PlatformRuntime,
    map: &SharedMap,
    shared: &RuntimeShared,
    thread_name: &str,
) -> bool {
    match catch_unwind(AssertUnwindSafe(|| {
        process_runtime_once(platform, map, shared)
    })) {
        Ok(()) => true,
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("unknown panic payload");
            log::error!("{thread_name} stopped after a runtime panic: {message}");
            false
        }
    }
}
