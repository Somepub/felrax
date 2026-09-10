use super::{RuntimeCommand, RuntimeHandle, RuntimeShared, RuntimeSnapshot};
use crate::{
    group::{GroupProtocol, GroupProtocolConfig},
    platform::PlatformRuntime,
    runtime::common::process_runtime_once,
};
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

#[derive(Debug, Clone, Copy)]
pub struct HostRuntimeSettings {
    pub gps: bool,
    pub default_protocol: Option<GroupProtocol>,
    pub protocols: GroupProtocolConfig,
}

impl HostRuntimeSettings {
    pub const fn new(
        default_protocol: Option<GroupProtocol>,
        protocols: GroupProtocolConfig,
    ) -> Self {
        Self {
            gps: true,
            default_protocol,
            protocols,
        }
    }

    pub fn from_codes(protocol: u32, protocols_mask: u32) -> Result<Self, String> {
        let default_protocol = if protocol == u32::MAX {
            None
        } else {
            Some(
                GroupProtocol::from_code(protocol)
                    .ok_or_else(|| format!("unsupported Felrax group protocol code {protocol}"))?,
            )
        };
        let protocols = GroupProtocolConfig::from_mask(protocols_mask);
        if protocols.first_enabled().is_none() {
            return Err("at least one Felrax group protocol must be enabled".to_owned());
        }
        if default_protocol.is_some_and(|protocol| !protocols.allows(protocol)) {
            return Err("selected Felrax group protocol is disabled".to_owned());
        }
        Ok(Self::new(default_protocol, protocols))
    }

    pub fn from_environment(default_protocol: Option<GroupProtocol>) -> Result<Self, String> {
        let default_protocol = match std::env::var("FELRAX_GROUP_PROTOCOL") {
            Ok(value) => {
                let code = value
                    .parse::<u32>()
                    .map_err(|error| format!("invalid FELRAX_GROUP_PROTOCOL: {error}"))?;
                Some(
                    GroupProtocol::from_code(code)
                        .ok_or_else(|| format!("unsupported Felrax group protocol code {code}"))?,
                )
            }
            Err(_) => default_protocol,
        };
        let protocols_mask = std::env::var("FELRAX_GROUP_PROTOCOLS")
            .ok()
            .map(|value| {
                value
                    .parse::<u32>()
                    .map_err(|error| format!("invalid FELRAX_GROUP_PROTOCOLS: {error}"))
            })
            .transpose()?
            .unwrap_or(GroupProtocolConfig::default().mask());
        let mut settings = Self::from_codes(
            default_protocol.map_or(u32::MAX, GroupProtocol::code),
            protocols_mask,
        )?;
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
        let tak_servers = Arc::new(crate::tak::TakServerManager::start(
            profile.clone(),
            dispatcher_handle.clone(),
        ));
        let felrax_servers = Arc::new(crate::servers::FelraxServerManager::start(
            profile.clone(),
            context.network.clone(),
            context.profile_store.data_dir(),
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
            tak_servers,
            felrax_servers,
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
