pub mod bus;
#[cfg(target_os = "android")]
pub mod jni;

use std::sync::{Arc, OnceLock};

use crate::plugin::bus::PluginBus;

static HOST_BUS: OnceLock<Arc<PluginBus>> = OnceLock::new();

pub fn init_host_bus() -> Arc<PluginBus> {
    HOST_BUS
        .get_or_init(|| Arc::new(bus::PluginBus::new()))
        .clone()
}

pub fn host_bus() -> Arc<PluginBus> {
    HOST_BUS.get().expect("host bus not initialized").clone()
}
