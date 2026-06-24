use crate::{
    dispatcher::Dispatcher,
    map::controller::MapController,
    network::bus::NetworkBus,
    profile::{ProfileHandle, load_profile},
};
use log::error;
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
) -> Result<PlatformRuntime, String> {
    let profile = load_profile(profile_dir);

    let network = Arc::new(NetworkBus::new());
    let controller = MapController::new(profile.clone());
    let dispatcher = Dispatcher::new(controller);

    let context = Arc::new(PlatformContext {
        profile,
        network: network.clone(),
    });

    let _ = PLATFORM_CONTEXT.set(context.clone());

    if config.gps {
        let gps = crate::platform::gps::GpsManager::new(dispatcher.handle());
        gps.start_location_updates()?;
    }

    if config.ipc {
        match crate::platform::ipc::run_host_ipc(network) {
            Ok(_) => {}
            Err(e) => error!("Failed to run host IPC: {}", e),
        }
    }

    Ok(PlatformRuntime {
        context,
        dispatcher,
    })
}
