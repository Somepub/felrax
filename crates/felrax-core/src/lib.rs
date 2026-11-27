//! Shared domain types, runtime services, map state, and platform abstractions.

pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

pub mod felrax_discovery {
    include!(concat!(env!("OUT_DIR"), "/felrax_discovery.rs"));
}

pub mod bbox;
pub mod camera;
pub mod coordinates;
pub(crate) mod diagnostics;
pub mod dispatcher;
pub mod envelope;
pub mod group;
pub mod map;
pub mod milgraphics;
pub mod milsymbol;
pub mod network;
pub mod notifications;
pub mod platform;
pub use crate::platform::ui_profile;
pub mod plugin;
pub mod profile;
pub mod runtime;
#[cfg(not(target_arch = "wasm32"))]
pub mod servers;
#[cfg(not(target_arch = "wasm32"))]
pub mod stress;
pub mod tak;
pub mod text;
pub mod time;
#[cfg(not(target_arch = "wasm32"))]
pub mod voice;

use crate::{map::MapError, network::NetworkError, platform::PlatformError};
use thiserror::Error;

#[derive(Debug, Error)]
/// An error returned by the Felrax core runtime.
pub enum Error {
    /// A transport or network operation failed.
    #[error(transparent)]
    Network(#[from] NetworkError),

    /// A map operation failed.
    #[error(transparent)]
    Map(#[from] MapError),

    /// A platform service operation failed.
    #[error(transparent)]
    Platform(#[from] PlatformError),
}
