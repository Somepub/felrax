use super::{RuntimeCommand, RuntimeHandle, RuntimeShared, RuntimeSnapshot};
use crate::{
    platform::{self, PlatformRuntime},
    runtime::common::process_runtime_once,
};
use galileo::SharedMap;
use parking_lot::RwLock;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use web_time::Instant;

pub struct WasmRuntime {
    platform: PlatformRuntime,
    map: SharedMap,
    shared: RuntimeShared,
}

impl WasmRuntime {
    pub fn start(
        mut platform: PlatformRuntime,
        map: SharedMap,
    ) -> Result<(Self, RuntimeHandle), String> {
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
            .mls_worker
            .handle()
            .set_runtime_waker(wake_tx.clone());

        {
            let wake_tx = wake_tx.clone();

            platform.context.network.set_wake_hook(move || {
                let _ = wake_tx.try_send(());
            });
        }

        if platform.context.gps.is_some() {
            platform::gps::wasm::WasmGpsManager::new(dispatcher_handle.clone())
                .start_location_updates()
                .map_err(|err| format!("Failed to start wasm GPS: {err}"))?;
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

        let handle = RuntimeHandle {
            command_tx,
            wake_tx,
            snapshot,
            running,
            map: map.clone(),
            dispatcher: dispatcher_handle,
            map_state,
            renderer,
            profile,
            context,
        };

        Ok((
            Self {
                platform,
                map,
                shared,
            },
            handle,
        ))
    }

    pub fn tick(&mut self) {
        if !self.shared.running.load(Ordering::SeqCst) {
            return;
        }

        while let Ok(command) = self.shared.command_rx.try_recv() {
            match command {
                RuntimeCommand::Stop => {
                    self.shared.running.store(false, Ordering::SeqCst);
                    return;
                }
            }
        }

        while self.shared.wake_rx.try_recv().is_ok() {}

        process_runtime_once(&mut self.platform, &self.map, &self.shared);
    }
}
