pub mod extensions;
pub mod gps;
#[cfg(target_os = "android")]
pub mod ime;
pub mod ipc;

use crate::{dispatcher::DispatcherHandle, network::bus::NetworkBus};
use std::sync::{Arc, OnceLock};

pub type PlatformContextHandle = Arc<PlatformContext>;

pub struct PlatformContext {
    pub dispatcher: DispatcherHandle,
    pub network: Arc<NetworkBus>,
}

static PLATFORM_CONTEXT: OnceLock<PlatformContextHandle> = OnceLock::new();

pub fn init_platform_context(
    dispatcher: DispatcherHandle,
    network: Arc<NetworkBus>,
) -> PlatformContextHandle {
    PLATFORM_CONTEXT
        .get_or_init(|| {
            Arc::new(PlatformContext {
                dispatcher,
                network,
            })
        })
        .clone()
}

pub fn get_platform_context() -> PlatformContextHandle {
    PLATFORM_CONTEXT
        .get()
        .expect("platform context not initialized")
        .clone()
}
