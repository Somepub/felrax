//! Construct shared platform services and stage their inbound work for the runtime.
//!
//! `PlatformContext` exposes service handles, while `PlatformRuntime` owns mutable
//! dispatcher/worker processing and deferred envelopes. This lets UI hosts share
//! the same profile, discovery state, and network bus rather than initialize copies.

use crate::map;
#[cfg(not(target_os = "android"))]
use crate::platform;
use crate::platform::location::{self, LastKnownLocationStore};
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
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};
use web_time::Instant;

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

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
    pub location: Arc<location::LocationService>,
    #[cfg(target_os = "android")]
    pub android_location_provider: Arc<location::AndroidLocationManager>,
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
    pub(crate) observed_state_refresh_pending: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) observed_state_refresh_running: Arc<AtomicBool>,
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
pub fn init_platform(profile_dir: impl AsRef<Path>) -> Result<PlatformRuntime, String> {
    let profile_store = load_profile_store(profile_dir);
    let last_known_location =
        LastKnownLocationStore::open(profile_store.data_dir(), profile_store.is_persistent());

    init_platform_with_store(profile_store, last_known_location)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn init_platform_with_protocol(
    profile_dir: impl AsRef<Path>,
    default_protocol: GroupProtocol,
) -> Result<PlatformRuntime, String> {
    let profile_store = load_profile_store(profile_dir);
    let last_known_location =
        LastKnownLocationStore::open(profile_store.data_dir(), profile_store.is_persistent());

    init_platform_with_protocol_and_store(profile_store, default_protocol, last_known_location)
}

#[cfg(target_arch = "wasm32")]
pub async fn init_platform_wasm() -> Result<PlatformRuntime, String> {
    init_platform_wasm_with_storage(WasmProfileStorage::LocalStorage).await
}

#[cfg(target_arch = "wasm32")]
pub async fn init_hosted_platform_wasm() -> Result<PlatformRuntime, String> {
    let platform = init_platform_wasm_with_storage(WasmProfileStorage::Memory).await?;
    platform.context.plugins.set_local_discovery(false);
    Ok(platform)
}

#[cfg(target_arch = "wasm32")]
async fn init_platform_wasm_with_storage(
    storage: WasmProfileStorage,
) -> Result<PlatformRuntime, String> {
    let profile_store = load_profile_store_wasm("felrax.profile", storage).await?;
    let last_known_location =
        LastKnownLocationStore::open_wasm(!matches!(storage, WasmProfileStorage::Memory)).await;

    init_platform_with_store(profile_store, last_known_location)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn init_platform_for_desktop_sdk(
    profile_dir: impl AsRef<Path>,
    default_protocol: GroupProtocol,
) -> Result<PlatformRuntime, String> {
    let profile_store = load_profile_store(profile_dir);
    let last_known_location =
        LastKnownLocationStore::open(profile_store.data_dir(), profile_store.is_persistent());

    init_platform_with_protocol_and_store(profile_store, default_protocol, last_known_location)
}

fn init_platform_with_store(
    profile_store: ProfileStoreHandle,
    last_known_location: LastKnownLocationStore,
) -> Result<PlatformRuntime, String> {
    init_platform_with_protocol_and_store(
        profile_store,
        GroupProtocol::StaticGroupKey,
        last_known_location,
    )
}

fn init_platform_with_protocol_and_store(
    profile_store: ProfileStoreHandle,
    default_protocol: GroupProtocol,
    last_known_location: LastKnownLocationStore,
) -> Result<PlatformRuntime, String> {
    if !default_protocol.is_available() {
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
    plugins.set_default_group_protocol(default_protocol);
    plugins.set_local_discovery(true);

    let location_services = location::create_platform_location_services(dispatcher.handle());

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
        location: location_services.location,
        #[cfg(target_os = "android")]
        android_location_provider: location_services.android_provider,
        default_protocol,
    });

    *platform_context_slot().write() = Some(context.clone());
    plugins.refresh();

    let settings = context.profile.read().settings.clone();
    location::apply_profile_settings(&context.location, &settings)?;
    log::info!("Location updates initialized");

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    std::thread::spawn(
        move || match ipc::run_host_ipc(plugins, ipc::DEFAULT_IPC_NAMESPACE) {
            Ok(_) => log::info!("Host IPC started"),
            Err(e) => log::error!("Failed to run host IPC: {}", e),
        },
    );

    Ok(PlatformRuntime {
        context,
        dispatcher,
        protocol_worker,
        history_transients: HashMap::new(),
        pending_transients: HashMap::new(),
        cache_transient_watermarks: HashMap::new(),
        deferred_groups: VecDeque::new(),
        observed_state_refresh_pending: false,
        #[cfg(not(target_arch = "wasm32"))]
        observed_state_refresh_running: Arc::new(AtomicBool::new(false)),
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
