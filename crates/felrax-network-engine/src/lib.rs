pub mod transport;

pub mod subscriptions {
    use crate::proto::message::GroupMembershipGrant;
    use prost::Message as _;

    pub fn grant_signing_bytes(grant: &GroupMembershipGrant) -> Vec<u8> {
        let mut unsigned = grant.clone();
        unsigned.signature.clear();
        unsigned.device_signature.clear();
        unsigned.encode_to_vec()
    }
}

pub mod proto {
    pub mod felrax_message {
        include!(concat!(env!("OUT_DIR"), "/felrax_message.rs"));
    }

    pub mod felrax_discovery {
        include!(concat!(env!("OUT_DIR"), "/felrax_discovery.rs"));
    }

    pub use felrax_discovery as discovery;
    pub use felrax_message as message;
}
