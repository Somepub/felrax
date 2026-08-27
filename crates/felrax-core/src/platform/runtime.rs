use crate::platform::gps;
use crate::{
    dispatcher::Dispatcher,
    map::MapController,
    network::{
        bus::NetworkBus,
        mls_worker::{MlsWorker, MlsWorkerHandle},
    },
    plugin::PluginHost,
    profile::{LocationSource, ProfileHandle, ProfileStoreHandle},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::profile::load_profile_store;

#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::platform::ipc;

#[cfg(target_arch = "wasm32")]
use crate::profile::{WasmProfileStorage, load_profile_store_wasm};

#[cfg(target_os = "android")]
use android_activity::AndroidApp;

use std::sync::{Arc, OnceLock};

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[derive(Debug, Clone)]
pub struct PlatformConfig {
    pub gps: bool,
    pub ipc: bool,
    pub ipc_namespace: String,
    #[cfg(target_arch = "wasm32")]
    pub wasm_storage: WasmProfileStorage,
}

impl Default for PlatformConfig {
    fn default() -> Self {
        Self {
            gps: true,
            ipc: true,
            ipc_namespace: "default".to_owned(),
            #[cfg(target_arch = "wasm32")]
            wasm_storage: WasmProfileStorage::LocalStorage,
        }
    }
}

pub struct PlatformContext {
    pub profile_store: ProfileStoreHandle,
    pub profile: ProfileHandle,
    pub network: Arc<NetworkBus>,
    pub mls_worker: MlsWorkerHandle,
    pub plugins: Arc<PluginHost>,
    pub gps: Option<Arc<gps::GpsManager>>,
    pub ipc_namespace: String,
}

pub type PlatformContextHandle = Arc<PlatformContext>;

pub struct PlatformRuntime {
    pub context: PlatformContextHandle,
    pub dispatcher: Dispatcher,
    pub mls_worker: MlsWorker,
}

static PLATFORM_CONTEXT: OnceLock<PlatformContextHandle> = OnceLock::new();

pub fn get_platform_context() -> PlatformContextHandle {
    try_get_platform_context().expect("Platform not initialized")
}

pub fn try_get_platform_context() -> Option<PlatformContextHandle> {
    PLATFORM_CONTEXT.get().cloned()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn init_platform(
    profile_dir: impl AsRef<Path>,
    config: PlatformConfig,
    #[cfg(target_os = "android")] app: &AndroidApp,
) -> Result<PlatformRuntime, String> {
    let profile_store = load_profile_store(profile_dir);

    init_platform_with_store(
        profile_store,
        config,
        #[cfg(target_os = "android")]
        app,
    )
}

#[cfg(target_arch = "wasm32")]
pub async fn init_platform_wasm(config: PlatformConfig) -> Result<PlatformRuntime, String> {
    let profile_store = load_profile_store_wasm("felrax.profile", config.wasm_storage).await;

    init_platform_with_store(profile_store, config)
}

fn init_platform_with_store(
    profile_store: ProfileStoreHandle,
    config: PlatformConfig,
    #[cfg(target_os = "android")] app: &AndroidApp,
) -> Result<PlatformRuntime, String> {
    let profile = profile_store.profile();
    let network = Arc::new(NetworkBus::new());
    let mls_worker = MlsWorker::start(profile_store.clone(), network.clone());

    let controller = MapController::new(profile_store.clone(), mls_worker.handle());
    let dispatcher = Dispatcher::new(controller);
    let plugins = PluginHost::new(
        profile_store.clone(),
        dispatcher.map_state(),
        dispatcher.handle(),
        network.clone(),
    );

    let gps = if config.gps {
        let gps = Arc::new(gps::GpsManager::new(dispatcher.handle()));
        let settings = profile.read().settings.clone();
        let interval_ms = settings
            .reporting_rate
            .interval_seconds(settings.manual_interval_seconds) as i64
            * 1000;
        let source = match settings.location_source {
            LocationSource::Auto => 0,
            LocationSource::GpsOnly => 1,
            LocationSource::NetworkOnly => 2,
        };

        #[cfg(target_arch = "wasm32")]
        {
            gps.apply_settings(settings.location_enabled, interval_ms, source);
            if let Err(err) = gps.start_location_updates() {
                log::warn!("Failed to start WASM GPS: {err}");
            }
        }

        #[cfg(any(target_os = "windows", target_os = "linux"))]
        {
            gps.apply_settings(settings.location_enabled, interval_ms, source);
            gps.start_location_updates()?;
        }

        #[cfg(target_os = "android")]
        {
            gps.start_location_updates(app)?;
            gps.apply_settings(settings.location_enabled, interval_ms, source);
        }

        log::info!("GPS location updates started");
        Some(gps)
    } else {
        None
    };

    let context = Arc::new(PlatformContext {
        profile_store,
        profile,
        network: network.clone(),
        mls_worker: mls_worker.handle(),
        plugins: plugins.clone(),
        gps,
        ipc_namespace: config.ipc_namespace.clone(),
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
        mls_worker,
    })
}
