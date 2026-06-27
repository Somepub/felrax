pub mod builder;

pub use builder::EnvelopeBuilder;
use thiserror::Error;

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

    #[error("Missing WebRTC signal")]
    MissingWebRtcSignal,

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
}
