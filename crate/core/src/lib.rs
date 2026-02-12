pub mod felrax_message {
    include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
}

pub mod device;
pub mod gps;
pub mod milsymbol;
pub mod plugin;
pub mod text;
