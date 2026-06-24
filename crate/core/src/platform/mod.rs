pub mod extensions;
pub mod gps;
#[cfg(target_os = "android")]
pub mod ime;
pub mod ipc;
mod runtime;

pub use runtime::{
    PlatformConfig, PlatformContext, PlatformContextHandle, PlatformRuntime, get_platform_context,
    init_platform,
};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum PlatformError {
    #[error("platform context not initialized")]
    ContextNotInitialized,
}
