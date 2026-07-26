pub mod builder;
mod crypto;
mod replay;
mod signature;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
pub use builder::EnvelopeBuilder;
pub(crate) use crypto::{clear_group_key_cache, forget_group_key};
pub use crypto::{decrypt_group_envelope, encrypt_group_envelope};
pub use replay::ReplayGuard;
pub use signature::{sign_encrypted_content, verify_encrypted_content_signature};
use thiserror::Error;
use uuid::Uuid;

pub(crate) fn random_message_id() -> Vec<u8> {
    URL_SAFE_NO_PAD
        .encode(Uuid::new_v4().as_bytes())
        .into_bytes()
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

    #[error("Envelope encryption failed")]
    Encrypt,

    #[error("Envelope decryption failed")]
    Decrypt,

    #[error("Encrypted envelope metadata does not match its payload")]
    MetadataMismatch,

    #[error("Invalid encrypted envelope nonce")]
    InvalidNonce,

    #[error("Invalid envelope group identifier")]
    InvalidGroup,

    #[error("Invalid or missing envelope signature")]
    InvalidSignature,
}

#[cfg(test)]
mod tests {
    use super::random_message_id;

    #[test]
    fn compact_message_ids_are_safe_for_legacy_string_decoders() {
        let id = random_message_id();

        assert_eq!(id.len(), 22);
        assert!(std::str::from_utf8(&id).is_ok());
        assert!(
            id.iter()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        );
    }
}
