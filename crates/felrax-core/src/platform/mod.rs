//! Platform services used by the Felrax runtime.

pub mod gpu;
pub mod ipc;
pub mod location;
pub mod plugins;
pub mod power;
mod runtime;
pub mod secure_storage;
pub mod ui_profile;

#[cfg(target_arch = "wasm32")]
pub mod web_store;

#[cfg(target_os = "android")]
pub mod jni;

#[cfg(target_os = "android")]
pub mod invite_io;

#[cfg(target_os = "android")]
pub mod orientation;

#[cfg(target_arch = "wasm32")]
pub use runtime::{init_hosted_platform_wasm, init_platform_wasm};

#[cfg(not(target_arch = "wasm32"))]
pub use runtime::{init_platform, init_platform_for_desktop_sdk, init_platform_with_protocol};

pub use gpu::gpu_percent;
pub use power::{PowerActivityState, activity_state, battery_percent};
pub(crate) use runtime::DeferredGroupEnvelope;
pub use runtime::{
    PlatformContext, PlatformContextHandle, PlatformRuntime, get_platform_context,
    try_get_platform_context,
};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum PlatformError {
    #[error("platform context not initialized")]
    ContextNotInitialized,
}
