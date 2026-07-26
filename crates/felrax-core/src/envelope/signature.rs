use super::EnvelopeError;
use crate::{
    felrax_message::EncryptedEnvelopeContent,
    profile::{Identity, uid_for_public_key},
};
use ed25519_dalek::{Signature, Signer as _, Verifier as _, VerifyingKey};
use prost::Message as _;
use zeroize::Zeroizing;

const SIGNATURE_DOMAIN: &[u8] = b"felrax-signed-message-v1";

pub fn sign_encrypted_content(
    content: &mut EncryptedEnvelopeContent,
    version: i32,
    group_id: &[u8],
    identity: &Identity,
) {
    let signing_key = identity.signing_key();
    content.sender_uid.clone_from(&identity.uid);
    content.signer_public_key = signing_key.verifying_key().to_bytes().to_vec();
    content.signature.clear();
    let encoded = signature_bytes(content, version, group_id);
    content.signature = signing_key.sign(&encoded).to_bytes().to_vec();
}

pub fn verify_encrypted_content_signature(
    content: &EncryptedEnvelopeContent,
    version: i32,
    group_id: &[u8],
) -> Result<[u8; 32], EnvelopeError> {
    let public_key: [u8; 32] = content
        .signer_public_key
        .as_slice()
        .try_into()
        .map_err(|_| EnvelopeError::InvalidSignature)?;
    let signature_value: [u8; 64] = content
        .signature
        .as_slice()
        .try_into()
        .map_err(|_| EnvelopeError::InvalidSignature)?;

    if content.sender_uid != uid_for_public_key(&public_key) {
        return Err(EnvelopeError::InvalidSignature);
    }

    let encoded = signature_bytes(content, version, group_id);
    VerifyingKey::from_bytes(&public_key)
        .map_err(|_| EnvelopeError::InvalidSignature)?
        .verify(&encoded, &Signature::from_bytes(&signature_value))
        .map_err(|_| EnvelopeError::InvalidSignature)?;
    Ok(public_key)
}

fn signature_bytes(
    content: &EncryptedEnvelopeContent,
    version: i32,
    group_id: &[u8],
) -> Zeroizing<Vec<u8>> {
    let mut unsigned = content.clone();
    unsigned.signature.clear();
    let content_bytes = unsigned.encode_to_vec();
    let mut bytes = Zeroizing::new(Vec::with_capacity(
        SIGNATURE_DOMAIN.len() + 4 + group_id.len() + content_bytes.len(),
    ));
    bytes.extend_from_slice(SIGNATURE_DOMAIN);
    bytes.extend_from_slice(&version.to_be_bytes());
    bytes.extend_from_slice(group_id);
    bytes.extend_from_slice(&content_bytes);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        envelope::EnvelopeBuilder,
        felrax_message::{Command, RemoveFeature, Version, command::Cmd},
    };

    #[test]
    fn signature_binds_sender_and_body() {
        let identity = Identity::generate();
        let mut content = EnvelopeBuilder::command(
            &identity,
            42,
            1,
            Command {
                cmd: Some(Cmd::RemoveFeature(RemoveFeature {
                    uid: "feature-1".to_owned(),
                })),
            },
        );
        let group_id = crate::group::encode_group_id(42);
        assert!(
            verify_encrypted_content_signature(&content, Version::Version1.into(), &group_id)
                .is_ok()
        );
        assert!(
            verify_encrypted_content_signature(
                &content,
                Version::Version1.into(),
                &crate::group::encode_group_id(43),
            )
            .is_err()
        );
        content.sender_uid = "forged".to_owned();
        assert!(
            verify_encrypted_content_signature(&content, Version::Version1.into(), &group_id)
                .is_err()
        );
    }
}
