//! Runtime startup, platform integration, and shared services.

#[cfg(not(target_arch = "wasm32"))]
use crate::{servers, tak};
pub mod common;

#[cfg(not(target_arch = "wasm32"))]
pub mod host;

#[cfg(target_arch = "wasm32")]
pub mod wasm;

#[cfg(not(target_arch = "wasm32"))]
pub use host::{HostRuntimeSettings, RuntimeHost, RuntimeOptions};

#[cfg(target_arch = "wasm32")]
pub use wasm::WasmRuntime;

use crate::{
    dispatcher::DispatcherHandle,
    map::{MapSelectionUiHandles, MapStateHandle, RendererHandle},
    platform::PlatformContextHandle,
    profile::ProfileHandle,
};
use crossbeam_channel::Sender;
use galileo::SharedMap;
use parking_lot::RwLock;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use web_time::Instant;

#[derive(Debug, Clone)]
pub enum RuntimeCommand {
    Stop,
}

#[derive(Debug, Clone, Default)]
pub struct RuntimeSnapshot {
    pub tick: u64,
    pub last_tick_ms: u128,
    pub local_restore_remaining: usize,
    pub local_restore_total: usize,
    pub last_work_ms: u64,
    pub last_wait_ms: u64,
    pub queued: bool,
    pub queued_events: usize,
    pub persistence_pending: usize,
    pub persistence_last_flush_ms: u64,
}

#[derive(Clone)]
pub struct RuntimeHandle {
    pub(crate) command_tx: Sender<RuntimeCommand>,
    pub(crate) wake_tx: Sender<()>,
    pub(crate) snapshot: Arc<RwLock<RuntimeSnapshot>>,
    pub(crate) running: Arc<AtomicBool>,
    pub(crate) map: SharedMap,
    pub(crate) dispatcher: DispatcherHandle,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) tak_servers: Arc<tak::TakServerManager>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) felrax_servers: Arc<servers::FelraxServerManager>,
    pub(crate) map_state: MapStateHandle,
    pub(crate) map_selection_ui: MapSelectionUiHandles,
    pub(crate) renderer: RendererHandle,
    pub(crate) profile: ProfileHandle,
    pub(crate) context: PlatformContextHandle,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) worker: Arc<parking_lot::Mutex<Option<std::thread::JoinHandle<()>>>>,
}

impl RuntimeHandle {
    /// Stop server managers and request termination of the runtime worker.
    ///
    /// Returning does not mean the worker has exited; use [`Self::shutdown`] to wait.
    pub fn stop(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.tak_servers.stop();
        #[cfg(not(target_arch = "wasm32"))]
        self.felrax_servers.stop();
        let _ = self.command_tx.send(RuntimeCommand::Stop);
        self.running.store(false, Ordering::SeqCst);
        self.wake();
    }

    /// Stop the runtime and wait for its worker to release the shared map.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn shutdown(&self) {
        self.stop();
        if let Some(worker) = self.worker.lock().take() {
            let _ = worker.join();
        }
    }

    /// Notify the worker to inspect its queues. Multiple wakes may coalesce.
    ///
    /// Enqueue the actual work before waking; a wake token carries no command.
    pub fn wake(&self) {
        let _ = self.wake_tx.try_send(());
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        self.snapshot.read().clone()
    }

    pub fn try_snapshot(&self) -> Option<RuntimeSnapshot> {
        self.snapshot.try_read().map(|snapshot| snapshot.clone())
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn map(&self) -> SharedMap {
        self.map.clone()
    }

    pub fn dispatcher(&self) -> DispatcherHandle {
        self.dispatcher.clone()
    }

    pub fn map_state(&self) -> MapStateHandle {
        self.map_state.clone()
    }

    pub fn map_selection_ui(&self) -> MapSelectionUiHandles {
        self.map_selection_ui.clone()
    }

    pub fn renderer(&self) -> RendererHandle {
        self.renderer.clone()
    }

    pub fn profile(&self) -> ProfileHandle {
        self.profile.clone()
    }

    pub fn context(&self) -> PlatformContextHandle {
        self.context.clone()
    }

    pub fn tak_server_status(&self, server_id: &str) -> Option<crate::profile::TakServerStatus> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.tak_servers.status(server_id)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = server_id;
            Some(crate::profile::TakServerStatus {
                groups: crate::profile::TakServerGroupStatus {
                    checked: true,
                    groups: Vec::new(),
                    error: Some("TAK Server API requires the native runtime".to_owned()),
                },
                contacts_checked: true,
                contacts_error: Some("TAK Server API requires the native runtime".to_owned()),
                missions_checked: true,
                missions_error: Some("TAK Server API requires the native runtime".to_owned()),
                ..Default::default()
            })
        }
    }

    pub fn tak_server_group_status(
        &self,
        server_id: &str,
    ) -> Option<crate::profile::TakServerGroupStatus> {
        self.tak_server_status(server_id)
            .map(|status| status.groups)
    }

    pub fn set_tak_server_groups(
        &self,
        server_id: &str,
        groups: Vec<crate::profile::TakServerGroup>,
    ) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.tak_servers.set_groups(server_id, groups)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (server_id, groups);
            false
        }
    }

    pub fn sync_tak_mission(&self, server_id: &str, mission_name: String) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.tak_servers.sync_mission(server_id, mission_name)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (server_id, mission_name);
            false
        }
    }

    pub fn list_tak_mission_files(&self, server_id: &str, mission_name: String) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.tak_servers.list_mission_files(server_id, mission_name)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (server_id, mission_name);
            false
        }
    }

    pub fn download_tak_mission_file(
        &self,
        server_id: &str,
        mission_name: String,
        content: crate::profile::TakServerMissionContent,
    ) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.tak_servers
                .download_mission_file(server_id, mission_name, content)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (server_id, mission_name, content);
            false
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for RuntimeHandle {
    fn drop(&mut self) {
        if Arc::strong_count(&self.worker) == 1 && self.worker.lock().is_some() {
            self.shutdown();
        }
    }
}

pub(crate) struct RuntimeShared {
    pub(crate) command_rx: crossbeam_channel::Receiver<RuntimeCommand>,
    pub(crate) wake_rx: crossbeam_channel::Receiver<()>,
    pub(crate) wake_tx: crossbeam_channel::Sender<()>,
    pub(crate) snapshot: Arc<RwLock<RuntimeSnapshot>>,
    pub(crate) running: Arc<AtomicBool>,
    pub(crate) started_at: Instant,
    pub(crate) last_pli_maintenance: RwLock<Instant>,
    pub(crate) last_location_maintenance: RwLock<Instant>,
}
