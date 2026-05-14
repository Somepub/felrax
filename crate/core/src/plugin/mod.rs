/*
+----------------------------+                     +-------------------------------+
|      Desktop plugin        |                     |        Desktop host           |
| desktop_network_plugin     |                     | felrax-desktop                |
|                            |                     |                               |
| gRPC client                |                     | UI + PluginBus                |
|            |               |                     |   - commands: plugin -> host  |
|            v               |                     |   - events:   host -> plugin  |
| sdk-thread                 |                     |            |                  |
|            | FFI           |                     |            v                  |
|            v               |                     | win_host / linux upcoming     |
| felrax_desktop_sdk.lib     |                     |   - accept plugins            |
|            |               |                     |   - ACK commands              |
|            v               |                     |   - broadcast events          |
| win_client / linux         |<------------------->|                               |
|            |               |                     |                               |
|            v               |                     |                               |
| reader thread: ACK + EVENT |                     |                               |
| writer thread: COMMAND     |                     |                               |
+----------------------------+                     +-------------------------------+
                                                                  |
+----------------------------+                     +-------------------------------+
|      Android plugin        |                     |        Android host           |
| NetworkPluginService       |                     | ee.felrax.android app         |
|                            |                     |                               |
| GrpcClient                 |                     | PluginDiscovery               |
|            |               |                     |   - finds plugin services     |
|            v               |                     |   - bindService start/stop    |
| FelraxBusClient            |                     | IFelraxBus service            |
|            | binder SDK    |                     |   - sendMessage bytes -> bus  |
|            v               |                     |   - registerListener events   |
| IFelraxBus / listener      |<------------------->| IFelraxBusListener callbacks  |
+---------------------------+                      +------------------------------+
 */

pub mod bus;
pub mod discover;
pub mod ipc;

use std::sync::{Arc, OnceLock};

use crate::{device::Device, plugin::bus::PluginBus};

// Global HOST_BUS used by IPC/JNI entrypoints to reach the host bus.
pub(crate) static HOST_BUS: OnceLock<Arc<PluginBus>> = OnceLock::new();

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

    #[error("Missing symbol in feature")]
    MissingSymbol,

    #[error("Invalid symbol in feature")]
    InvalidSymbol,

    #[error("Video frame error: {0}")]
    VideoFrame(String),
}

pub fn init_host_bus(device: &Device) -> Arc<PluginBus> {
    HOST_BUS
        .get_or_init(|| Arc::new(PluginBus::new(device)))
        .clone()
}

pub fn get_host_bus() -> Arc<PluginBus> {
    HOST_BUS.get().expect("host bus not initialized").clone()
}
