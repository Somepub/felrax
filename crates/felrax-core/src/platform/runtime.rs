//! Construct shared platform services and stage their inbound work for the runtime.
//!
//! `PlatformContext` exposes service handles, while `PlatformRuntime` owns mutable
//! dispatcher/worker processing and deferred envelopes. This lets UI hosts share
//! the same profile, discovery state, and network bus rather than initialize copies.

use crate::map;
#[cfg(not(target_os = "android"))]
use crate::platform;
use crate::platform::gps::{self, LastKnownLocationStore};
use crate::{
    dispatcher::Dispatcher,
    group::{self, GroupId, GroupProtocol},
    map::MapController,
    network::{
        bus::{InboundEnvelope, NetworkBus},
        protocol_worker::{GroupMessageWorker, GroupMessageWorkerHandle, GroupMessageWorkerResult},
    },
    notifications::NotificationCenterHandle,
    plugin::PluginHost,
    profile::{ProfileHandle, ProfileStoreHandle},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::camera;

#[cfg(not(target_arch = "wasm32"))]
use crate::profile::load_profile_store;

#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::platform::ipc;

#[cfg(target_arch = "wasm32")]
use crate::profile::{WasmProfileStorage, load_profile_store_wasm};

use parking_lot::RwLock;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock};
use web_time::Instant;

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[derive(Debug, Clone)]
pub struct PlatformConfig {
    pub gps: bool,
    pub defer_gps_start: bool,
    pub ipc: bool,
    pub discovery: bool,
    pub ipc_namespace: String,
    pub default_protocol: GroupProtocol,
    #[cfg(target_arch = "wasm32")]
    pub wasm_storage: WasmProfileStorage,
}

impl Default for PlatformConfig {
    fn default() -> Self {
        Self {
            gps: true,
            defer_gps_start: false,
            ipc: true,
            discovery: true,
            ipc_namespace: "default".to_owned(),
            default_protocol: GroupProtocol::StaticGroupKey,
            #[cfg(target_arch = "wasm32")]
            wasm_storage: WasmProfileStorage::LocalStorage,
        }
    }
}

pub struct PlatformContext {
    pub profile_store: ProfileStoreHandle,
    pub profile: ProfileHandle,
    pub network: Arc<NetworkBus>,
    pub(crate) map_checkpoints: map::LocalMapCheckpointStore,
    #[cfg(not(target_arch = "wasm32"))]
    pub camera: camera::CameraServiceHandle,
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    pub desktop_camera: camera::desktop::DesktopCameraServiceHandle,
    #[cfg(not(target_os = "android"))]
    pub desktop_plugins: platform::plugins::DesktopPluginRegistryHandle,
    pub discovery: group::discovery::DiscoveryServiceHandle,
    pub protocol_worker: GroupMessageWorkerHandle,
    pub plugins: Arc<PluginHost>,
    pub notifications: NotificationCenterHandle,
    pub gps: Option<Arc<gps::GpsManager>>,
    pub ipc_namespace: String,
    pub default_protocol: GroupProtocol,
}

impl PlatformContext {
    pub fn replay_checkpoint(&self, server_id: &str) -> Option<Vec<u8>> {
        self.map_checkpoints.load(server_id)
    }
}

pub type PlatformContextHandle = Arc<PlatformContext>;

pub struct PlatformRuntime {
    pub context: PlatformContextHandle,
    pub dispatcher: Dispatcher,
    pub protocol_worker: GroupMessageWorker,
    pub(crate) history_transients: HashMap<(u8, GroupId, String), GroupMessageWorkerResult>,
    pub(crate) pending_transients: HashMap<(u8, GroupId, String), GroupMessageWorkerResult>,
    pub(crate) cache_transient_watermarks: HashMap<(u8, GroupId, String), u64>,
    pub(crate) deferred_groups: VecDeque<DeferredGroupEnvelope>,
}

pub(crate) struct DeferredGroupEnvelope {
    pub inbound: InboundEnvelope,
    pub first_seen: Instant,
}

static PLATFORM_CONTEXT: OnceLock<RwLock<Option<PlatformContextHandle>>> = OnceLock::new();

fn platform_context_slot() -> &'static RwLock<Option<PlatformContextHandle>> {
    PLATFORM_CONTEXT.get_or_init(|| RwLock::new(None))
}

pub fn get_platform_context() -> Option<PlatformContextHandle> {
    try_get_platform_context()
}

pub fn try_get_platform_context() -> Option<PlatformContextHandle> {
    platform_context_slot().read().clone()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn init_platform(
    profile_dir: impl AsRef<Path>,
    config: PlatformConfig,
) -> Result<PlatformRuntime, String> {
    let profile_store = load_profile_store(profile_dir);
    let last_known_location =
        LastKnownLocationStore::open(profile_store.data_dir(), profile_store.is_persistent());

    init_platform_with_store(profile_store, config, last_known_location)
}

#[cfg(target_arch = "wasm32")]
pub async fn init_platform_wasm(config: PlatformConfig) -> Result<PlatformRuntime, String> {
    let profile_store = load_profile_store_wasm("felrax.profile", config.wasm_storage).await?;
    let last_known_location = LastKnownLocationStore::open_wasm(!matches!(
        config.wasm_storage,
        WasmProfileStorage::Memory
    ))
    .await;

    init_platform_with_store(profile_store, config, last_known_location)
}

fn init_platform_with_store(
    profile_store: ProfileStoreHandle,
    config: PlatformConfig,
    last_known_location: LastKnownLocationStore,
) -> Result<PlatformRuntime, String> {
    if !config.default_protocol.is_available() {
        return Err("selected Felrax group protocol is disabled".to_owned());
    }
    let profile = profile_store.profile();
    let network = Arc::new(NetworkBus::new());
    let discovery = Arc::new(group::discovery::DiscoveryService::new(network.clone()));
    #[cfg(not(target_arch = "wasm32"))]
    let camera = Arc::new(camera::CameraService::new());
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    let desktop_camera = Arc::new(camera::desktop::DesktopCameraService::new());
    #[cfg(not(target_os = "android"))]
    let desktop_plugins = Arc::new(platform::plugins::DesktopPluginRegistry::new());
    let protocol_worker = GroupMessageWorker::start_with_discovery(
        profile_store.clone(),
        network.clone(),
        discovery.clone(),
    )?;

    let controller = MapController::new_with_discovery(
        profile_store.clone(),
        protocol_worker.handle(),
        last_known_location,
        discovery.clone(),
    );
    let map_checkpoints = controller.local_checkpoint_store();
    let dispatcher = Dispatcher::new(controller);
    let plugins = PluginHost::new_with_discovery(
        profile_store.clone(),
        dispatcher.map_state(),
        dispatcher.handle(),
        network.clone(),
        discovery.clone(),
    );
    let notifications = plugins.notifications();
    plugins.set_default_group_protocol(config.default_protocol);
    plugins.set_local_discovery(config.discovery);

    let gps = config
        .gps
        .then(|| Arc::new(gps::GpsManager::new(dispatcher.handle())));

    let context = Arc::new(PlatformContext {
        profile_store,
        profile,
        network: network.clone(),
        map_checkpoints,
        #[cfg(not(target_arch = "wasm32"))]
        camera,
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        desktop_camera,
        #[cfg(not(target_os = "android"))]
        desktop_plugins,
        discovery,
        protocol_worker: protocol_worker.handle(),
        plugins: plugins.clone(),
        notifications,
        gps,
        ipc_namespace: config.ipc_namespace.clone(),
        default_protocol: config.default_protocol,
    });

    *platform_context_slot().write() = Some(context.clone());
    plugins.refresh();

    if !config.defer_gps_start {
        if let Some(gps) = context.gps.as_ref() {
            let settings = context.profile.read().settings.clone();
            gps::apply_profile_settings(gps, &settings)?;
            log::info!("GPS location updates started");
        }
    }

    if config.ipc {
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        std::thread::spawn(
            move || match ipc::run_host_ipc(plugins, &config.ipc_namespace) {
                Ok(_) => log::info!("Host IPC started"),
                Err(e) => log::error!("Failed to run host IPC: {}", e),
            },
        );
    }

    Ok(PlatformRuntime {
        context,
        dispatcher,
        protocol_worker,
        history_transients: HashMap::new(),
        pending_transients: HashMap::new(),
        cache_transient_watermarks: HashMap::new(),
        deferred_groups: VecDeque::new(),
    })
}

impl Drop for PlatformRuntime {
    fn drop(&mut self) {
        let mut current = platform_context_slot().write();
        if current
            .as_ref()
            .is_some_and(|context| Arc::ptr_eq(context, &self.context))
        {
            current.take();
        }
    }
}
