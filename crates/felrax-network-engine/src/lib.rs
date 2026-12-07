//! Transport-neutral networking primitives and protocol workers for Felrax.

pub mod transport;

/// WebSocket subprotocol for Felrax protobuf protocol version 1.
pub const RELAY_WEBSOCKET_PROTOCOL: &str = "felrax.protobuf.v1";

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
