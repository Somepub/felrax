//! Envelope builders, compact random identifiers, decoding errors, and replay filtering.

pub mod builder;
mod replay;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
pub use builder::EnvelopeBuilder;
use rand::RngExt as _;
pub use replay::ReplayGuard;
use thiserror::Error;

pub(crate) fn random_message_id() -> Vec<u8> {
    random_id_bytes().to_vec()
}

pub fn random_object_id() -> String {
    URL_SAFE_NO_PAD.encode(random_id_bytes())
}

fn random_id_bytes() -> [u8; 8] {
    let mut id = [0; 8];
    rand::rng().fill(&mut id);
    id
}

#[derive(Debug, Error)]
pub enum EnvelopeError {
    #[error("Missing envelope body")]
    MissingBody,

    #[error("Missing envelope event")]
    MissingEvent,

    #[error("Missing envelope command")]
    MissingCommand,

    #[error("Missing feature")]
    MissingFeature,

    #[error("Missing feature geometry")]
    MissingGeometry,

    #[error("Missing feature position")]
    MissingPosition,

    #[error("Missing chat message")]
    MissingChatMessage,

    #[error("Missing stream announce")]
    MissingStreamAnnounce,

    #[error("Missing camera signal")]
    MissingCameraSignal,

    #[error("Invalid envelope body")]
    InvalidBody,

    #[error("Invalid envelope command")]
    InvalidCommand,

    #[error("Invalid envelope event")]
    InvalidEvent,

    #[error("Invalid feature geometry, current: {0}")]
    InvalidGeometry(String),

    #[error("Envelope decode failed: {0}")]
    Decode(String),

    #[error("Envelope encode failed: {0}")]
    Encode(String),

    #[error("Invalid envelope group identifier")]
    InvalidGroup,
}

#[cfg(test)]
mod tests {
    use super::random_message_id;

    #[test]
    fn compact_message_ids_are_eight_binary_bytes() {
        let id = random_message_id();

        assert_eq!(id.len(), 8);
    }
}
