pub mod gps;
pub mod ipc;
pub mod plugins;
mod runtime;
pub mod secure_storage;
pub mod ui_profile;

#[cfg(target_os = "android")]
pub mod jni;

#[cfg(target_os = "android")]
pub mod invite_io;

#[cfg(target_os = "android")]
pub mod orientation;

#[cfg(target_os = "android")]
pub mod ime;

#[cfg(target_arch = "wasm32")]
pub use runtime::init_platform_wasm;

#[cfg(not(target_arch = "wasm32"))]
pub use runtime::init_platform;

pub use runtime::{
    PlatformConfig, PlatformContext, PlatformContextHandle, PlatformRuntime, get_platform_context,
    try_get_platform_context,
};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum PlatformError {
    #[error("platform context not initialized")]
    ContextNotInitialized,
}
