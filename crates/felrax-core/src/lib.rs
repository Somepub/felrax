//! Shared domain types, runtime services, map state, and platform abstractions.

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
pub mod plugin;
pub mod profile;
pub mod runtime;
pub mod tak;
pub mod tasks;
pub mod text;
pub mod time;

#[cfg(not(target_arch = "wasm32"))]
pub mod servers;

pub use crate::platform::ui_profile;
use crate::{map::MapError, network::NetworkError, platform::PlatformError};
use thiserror::Error;

pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

pub mod felrax_discovery {
    include!(concat!(env!("OUT_DIR"), "/felrax_discovery.rs"));
}

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Network(#[from] NetworkError),

    #[error(transparent)]
    Map(#[from] MapError),

    #[error(transparent)]
    Platform(#[from] PlatformError),
}
