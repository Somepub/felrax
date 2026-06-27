use crate::{
    dispatcher::Dispatcher,
    map::controller::MapController,
    network::bus::NetworkBus,
    profile::{ProfileHandle, ProfileStoreHandle, load_profile_store},
};
#[cfg(target_os = "android")]
use android_activity::AndroidApp;
use log::{error, info};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

#[derive(Debug, Clone)]
pub struct PlatformConfig {
    pub gps: bool,
    pub ipc: bool,
}

impl Default for PlatformConfig {
    fn default() -> Self {
        Self {
            gps: true,
            ipc: true,
        }
    }
}

pub struct PlatformContext {
    pub profile_store: ProfileStoreHandle,
    pub profile: ProfileHandle,
    pub network: Arc<NetworkBus>,
}

pub type PlatformContextHandle = Arc<PlatformContext>;

pub struct PlatformRuntime {
    pub context: PlatformContextHandle,
    pub dispatcher: Dispatcher,
}

static PLATFORM_CONTEXT: OnceLock<PlatformContextHandle> = OnceLock::new();

pub fn get_platform_context() -> PlatformContextHandle {
    PLATFORM_CONTEXT
        .get()
        .expect("Platform not initialized")
        .clone()
}

pub fn init_platform(
    profile_dir: impl AsRef<Path>,
    config: PlatformConfig,
    #[cfg(target_os = "android")] app: &AndroidApp,
) -> Result<PlatformRuntime, String> {
    let profile_store = load_profile_store(profile_dir);
    let profile = profile_store.profile();

    let network = Arc::new(NetworkBus::new());

    let controller = MapController::new(profile.clone());
    let dispatcher = Dispatcher::new(controller);

    let context = Arc::new(PlatformContext {
        profile_store,
        profile,
        network: network.clone(),
    });

    let _ = PLATFORM_CONTEXT.set(context.clone());

    if config.gps {
        let gps = crate::platform::gps::GpsManager::new(dispatcher.handle());
        #[cfg(not(target_os = "android"))]
        gps.start_location_updates()?;
        #[cfg(target_os = "android")]
        gps.start_location_updates(app)?;
        info!("GPS location updates started");
    }

    if config.ipc {
        #[cfg(not(target_os = "android"))]
        std::thread::spawn(move || match crate::platform::ipc::run_host_ipc(network) {
            Ok(_) => info!("Host IPC started"),
            Err(e) => error!("Failed to run host IPC: {}", e),
        });
    }

    Ok(PlatformRuntime {
        context,
        dispatcher,
    })
}
