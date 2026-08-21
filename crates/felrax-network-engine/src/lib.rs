pub mod grpc;

pub mod proto {
    pub mod message {
        include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
    }

    pub mod discovery {
        include!(concat!(env!("OUT_DIR"), "/felrax_discovery.rs"));
    }
}
