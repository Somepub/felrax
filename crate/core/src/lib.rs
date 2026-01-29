pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

pub mod device;
pub mod gps;
pub mod pli;
pub mod plugin;

use crate::plugin::bus::PluginBus;

#[cfg(target_os = "android")]
mod jni {
    pub mod plugin_jni {
        include!("plugin/jni.rs");
    }
}
