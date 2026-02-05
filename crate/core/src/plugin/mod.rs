pub mod bus;
pub mod desktop_ipc;
pub mod discover;
#[cfg(target_os = "android")]
pub mod jni;

use std::sync::{Arc, OnceLock};

use crate::plugin::bus::PluginBus;

static HOST_BUS: OnceLock<Arc<PluginBus>> = OnceLock::new();

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("Layer operation failed: {0}")]
    LayerOp(String),

    #[error("Invalid plugin body")]
    InvalidPluginBody,

    #[error("Invalid plugin command")]
    InvalidPluginCommand,

    #[error("Missing feature in plugin command")]
    MissingFeature,

    #[error("Missing geometry in feature")]
    MissingGeom,

    #[error("Missing position in feature")]
    MissingPos,
}

pub fn get_host_bus() -> Arc<PluginBus> {
    HOST_BUS.get_or_init(|| Arc::new(PluginBus::new())).clone()
}
