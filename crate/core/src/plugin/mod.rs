pub mod bus;
#[cfg(target_os = "android")]
pub mod jni;

use std::sync::{Arc, OnceLock};

use crate::plugin::bus::PluginBus;

static HOST_BUS: OnceLock<Arc<PluginBus>> = OnceLock::new();

pub fn get_host_bus() -> Arc<PluginBus> {
    HOST_BUS.get_or_init(|| Arc::new(PluginBus::new())).clone()
}
