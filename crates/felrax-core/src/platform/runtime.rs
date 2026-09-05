use crate::platform::gps::{self, LastKnownLocationStore};
use crate::{
    dispatcher::Dispatcher,
    group::{GroupId, GroupProtocol, GroupProtocolConfig},
    map::MapController,
    network::{
        bus::NetworkBus,
        group_worker::{
            GroupMessageWorker, GroupMessageWorkerHandle, GroupMessageWorkerResult,
            PlainGroupMessageProcessor,
        },
    },
    notifications::NotificationCenterHandle,
    plugin::PluginHost,
    profile::{ProfileHandle, ProfileStoreHandle},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::profile::load_profile_store;

#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::platform::ipc;

#[cfg(target_arch = "wasm32")]
use crate::profile::{WasmProfileStorage, load_profile_store_wasm};

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[derive(Debug, Clone)]
pub struct PlatformConfig {
    pub gps: bool,
    pub defer_gps_start: bool,
    pub ipc: bool,
    pub discovery: bool,
    pub ipc_namespace: String,
    pub group_protocol: GroupProtocol,
    pub group_protocols: GroupProtocolConfig,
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
            group_protocol: GroupProtocol::Mls,
            group_protocols: GroupProtocolConfig::default(),
            #[cfg(target_arch = "wasm32")]
            wasm_storage: WasmProfileStorage::LocalStorage,
        }
    }
}

pub struct PlatformContext {
    pub profile_store: ProfileStoreHandle,
    pub profile: ProfileHandle,
    pub network: Arc<NetworkBus>,
    pub group_worker: GroupMessageWorkerHandle,
    pub plugins: Arc<PluginHost>,
    pub notifications: NotificationCenterHandle,
    pub gps: Option<Arc<gps::GpsManager>>,
    pub ipc_namespace: String,
    pub group_protocol: GroupProtocol,
    pub group_protocols: GroupProtocolConfig,
}

pub type PlatformContextHandle = Arc<PlatformContext>;

pub struct PlatformRuntime {
    pub context: PlatformContextHandle,
    pub dispatcher: Dispatcher,
    pub group_worker: GroupMessageWorker,
    pub(crate) plain_processor: PlainGroupMessageProcessor,
    pub(crate) history_transients: HashMap<(u8, GroupId, String), GroupMessageWorkerResult>,
    pub(crate) pending_transients: HashMap<(u8, GroupId, String), GroupMessageWorkerResult>,
}

static PLATFORM_CONTEXT: OnceLock<PlatformContextHandle> = OnceLock::new();

pub fn get_platform_context() -> Option<PlatformContextHandle> {
    try_get_platform_context()
}

pub fn try_get_platform_context() -> Option<PlatformContextHandle> {
    PLATFORM_CONTEXT.get().cloned()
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
    let profile_store = load_profile_store_wasm("felrax.profile", config.wasm_storage).await;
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
    let profile = profile_store.profile();
    let network = Arc::new(NetworkBus::new());
    let group_worker = GroupMessageWorker::start(profile_store.clone(), network.clone())?;
    let plain_processor = PlainGroupMessageProcessor::new(profile_store.clone(), network.clone());

    let controller = MapController::new_with_last_known_location(
        profile_store.clone(),
        group_worker.handle(),
        last_known_location,
    );
    let dispatcher = Dispatcher::new(controller);
    let plugins = PluginHost::new(
        profile_store.clone(),
        dispatcher.map_state(),
        dispatcher.handle(),
        network.clone(),
    );
    let notifications = plugins.notifications();
    plugins.set_default_group_protocol(config.group_protocol);
    plugins.set_group_protocol_config(config.group_protocols);
    plugins.set_local_discovery(config.discovery);

    let gps = if config.gps {
        let gps = Arc::new(gps::GpsManager::new(dispatcher.handle()));
        if !config.defer_gps_start {
            let settings = profile.read().settings.clone();
            gps::apply_profile_settings(&gps, &settings)?;
            log::info!("GPS location updates started");
        }
        Some(gps)
    } else {
        None
    };

    let context = Arc::new(PlatformContext {
        profile_store,
        profile,
        network: network.clone(),
        group_worker: group_worker.handle(),
        plugins: plugins.clone(),
        notifications,
        gps,
        ipc_namespace: config.ipc_namespace.clone(),
        group_protocol: config.group_protocol,
        group_protocols: config.group_protocols,
    });

    let _ = PLATFORM_CONTEXT.set(context.clone());
    plugins.refresh();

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
        group_worker,
        plain_processor,
        history_transients: HashMap::new(),
        pending_transients: HashMap::new(),
    })
}
