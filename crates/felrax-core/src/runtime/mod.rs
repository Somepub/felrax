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
    map::{MapStateHandle, RendererHandle},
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
    pub(crate) renderer: RendererHandle,
    pub(crate) profile: ProfileHandle,
    pub(crate) context: PlatformContextHandle,
}

impl RuntimeHandle {
    pub fn stop(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.tak_servers.stop();
        #[cfg(not(target_arch = "wasm32"))]
        self.felrax_servers.stop();
        let _ = self.command_tx.send(RuntimeCommand::Stop);
        self.running.store(false, Ordering::SeqCst);
        self.wake();
    }

    pub fn wake(&self) {
        let _ = self.wake_tx.try_send(());
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        self.snapshot.read().clone()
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

    pub fn renderer(&self) -> RendererHandle {
        self.renderer.clone()
    }

    pub fn profile(&self) -> ProfileHandle {
        self.profile.clone()
    }

    pub fn context(&self) -> PlatformContextHandle {
        self.context.clone()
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
