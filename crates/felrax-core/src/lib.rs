pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

pub mod bbox;
#[cfg(feature = "native")]
pub mod camera;
pub mod dispatcher;
pub mod envelope;
pub mod group;
pub mod map;
pub mod milgraphics;
pub mod milsymbol;
pub mod network;
pub mod platform;
pub mod profile;
pub mod runtime;
pub mod text;
#[cfg(feature = "native")]
pub mod util;

use crate::{map::MapError, network::NetworkError, platform::PlatformError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Network(#[from] NetworkError),

    #[error(transparent)]
    Map(#[from] MapError),

    #[error(transparent)]
    Platform(#[from] PlatformError),
}
