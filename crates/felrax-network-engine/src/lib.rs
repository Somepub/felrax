//! Transport-neutral networking primitives and protocol workers for Felrax.

pub mod transport;

pub mod proto {
    #[allow(clippy::double_must_use)]
    pub mod felrax_message {
        include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
    }

    pub mod felrax_discovery {
        include!(concat!(env!("OUT_DIR"), "/felrax_discovery.rs"));
    }

    pub use felrax_discovery as discovery;
    pub use felrax_message as message;
}
