#[cfg(feature = "native")]
pub mod camera;
pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

#[cfg(all(target_os = "android", feature = "native"))]
pub mod android_ime;

pub mod bbox;
pub mod device;
pub mod gps;
pub mod group;
pub mod map;
pub mod milgraphics;
pub mod milsymbol;
#[cfg(feature = "native")]
pub mod plugin;
pub mod sdk;
pub mod symbols;
#[cfg(feature = "native")]
pub mod text;
#[cfg(feature = "native")]
pub mod util;
