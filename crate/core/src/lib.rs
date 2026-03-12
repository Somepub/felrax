use log::debug;

pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

#[cfg(target_os = "android")]
pub mod android_ime;

pub mod device;
pub mod gps;
pub mod group;
pub mod milgraphics;
pub mod milsymbol;
pub mod plugin;
pub mod text;
pub mod util;
