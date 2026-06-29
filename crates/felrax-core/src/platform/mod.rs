pub mod extensions;
pub mod gps;
#[cfg(target_os = "android")]
pub mod ime;
pub mod ipc;
mod runtime;

#[cfg(target_arch = "wasm32")]
pub use runtime::init_platform_wasm;

#[cfg(not(target_arch = "wasm32"))]
pub use runtime::init_platform;

pub use runtime::{
    PlatformConfig, PlatformContext, PlatformContextHandle, PlatformRuntime, get_platform_context,
};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum PlatformError {
    #[error("platform context not initialized")]
    ContextNotInitialized,
}
