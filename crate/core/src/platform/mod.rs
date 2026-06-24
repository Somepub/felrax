pub mod extensions;
pub mod gps;
#[cfg(target_os = "android")]
pub mod ime;
pub mod ipc;

use crate::{dispatcher::DispatcherHandle, network::bus::NetworkBus};
use std::sync::{Arc, OnceLock};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum PlatformError {
    #[error("platform context not initialized")]
    ContextNotInitialized,
}

pub type PlatformContextHandle = Arc<PlatformContext>;

pub struct PlatformContext {
    pub dispatcher: DispatcherHandle,
    pub network: Arc<NetworkBus>,
}

static PLATFORM_CONTEXT: OnceLock<PlatformContextHandle> = OnceLock::new();

pub fn init_platform_context() -> PlatformContextHandle {
    PLATFORM_CONTEXT
        .get_or_init(|| {
            Arc::new(PlatformContext {
                network: Arc::new(NetworkBus::new(Device::new())),
                dispatcher: DispatcherHandle::new(),
            })
        })
        .clone()
}

pub fn get_platform_context() -> Result<PlatformContextHandle, PlatformError> {
    PLATFORM_CONTEXT
        .get()
        .ok_or(PlatformError::ContextNotInitialized)
        .map(|h| h.clone())
}
