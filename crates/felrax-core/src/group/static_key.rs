use crate::{
    felrax_discovery::StaticGroupKeyPackage, felrax_message::StaticGroupPayload, group::GroupId,
    profile::Identity,
};
use aes_gcm::{
    Aes128Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use prost::Message;
use rand::RngCore;
use sha2::{Digest, Sha256};

pub const KEY_LEN: usize = 16;
pub const NONCE_LEN: usize = 12;
pub const KEY_ID_LEN: usize = 8;

pub fn generate_key() -> [u8; KEY_LEN] {
    let mut key = [0; KEY_LEN];
    rand::rng().fill_bytes(&mut key);
    key
}

pub fn key_id(key: &[u8; KEY_LEN]) -> [u8; KEY_ID_LEN] {
    let digest = Sha256::digest(key);
    let mut id = [0u8; KEY_ID_LEN];
    id.copy_from_slice(&digest[..KEY_ID_LEN]);
    id
}

pub fn encrypt(
    key: &[u8; KEY_LEN],
    group_id: GroupId,
    sender_device_id: impl Into<String>,
    sequence: u64,
    plaintext: &[u8],
) -> anyhow::Result<StaticGroupPayload> {
    let sender_device_id = sender_device_id.into();
    let mut nonce = [0; NONCE_LEN];
    rand::rng().fill_bytes(&mut nonce);
    let cipher = Aes128Gcm::new_from_slice(key)
        .map_err(|_| anyhow::anyhow!("invalid AES-128 static group key"))?;
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad: &aad(group_id, &sender_device_id, sequence, key),
            },
        )
        .map_err(|_| anyhow::anyhow!("static group encryption failed"))?;
    Ok(StaticGroupPayload {
        key_id: key_id(key).to_vec(),
        sender_device_id,
        sequence,
        nonce: nonce.to_vec(),
        ciphertext,
        signature: Vec::new(),
    })
}

pub fn encrypt_signed(
    identity: &Identity,
    key: &[u8; KEY_LEN],
    group_id: GroupId,
    sequence: u64,
    plaintext: &[u8],
) -> anyhow::Result<StaticGroupPayload> {
    let mut payload = encrypt(key, group_id, identity.device_id(), sequence, plaintext)?;
    payload.signature = identity
        .sign_bytes(&signing_bytes(group_id, &payload))
        .to_vec();
    Ok(payload)
}

pub fn decrypt(
    key: &[u8; KEY_LEN],
    group_id: GroupId,
    payload: &StaticGroupPayload,
) -> anyhow::Result<Vec<u8>> {
    let expected_key_id = key_id(key);
    if payload.key_id.as_slice() != expected_key_id {
        anyhow::bail!("static group key ID mismatch");
    }
    let nonce: [u8; NONCE_LEN] = payload
        .nonce
        .as_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid static group nonce"))?;
    let cipher = Aes128Gcm::new_from_slice(key)
        .map_err(|_| anyhow::anyhow!("invalid AES-128 static group key"))?;
    cipher
        .decrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &payload.ciphertext,
                aad: &aad(group_id, &payload.sender_device_id, payload.sequence, key),
            },
        )
        .map_err(|_| anyhow::anyhow!("static group authentication failed"))
}

pub fn verify_signature(
    group_id: GroupId,
    payload: &StaticGroupPayload,
    signing_public_key: &[u8; 32],
) -> bool {
    let Ok(signature): Result<[u8; 64], _> = payload.signature.as_slice().try_into() else {
        return false;
    };
    VerifyingKey::from_bytes(signing_public_key)
        .ok()
        .is_some_and(|key| {
            key.verify(
                &signing_bytes(group_id, payload),
                &Signature::from_bytes(&signature),
            )
            .is_ok()
        })
}

pub fn wrap_key(
    identity: &Identity,
    group_id: GroupId,
    key: &[u8; KEY_LEN],
    recipient_device_id: impl Into<Vec<u8>>,
    recipient_encryption_public_key: &[u8; 32],
) -> anyhow::Result<StaticGroupKeyPackage> {
    let recipient_device_id = recipient_device_id.into();
    let mut ephemeral_bytes = [0; 32];
    rand::rng().fill_bytes(&mut ephemeral_bytes);
    let ephemeral_secret = x25519_dalek::StaticSecret::from(ephemeral_bytes);
    let ephemeral_public = x25519_dalek::PublicKey::from(&ephemeral_secret);
    let shared = ephemeral_secret.diffie_hellman(&x25519_dalek::PublicKey::from(
        *recipient_encryption_public_key,
    ));
    let wrapping_key = wrapping_key(shared.as_bytes(), group_id, &key_id(key));
    let mut nonce = [0; NONCE_LEN];
    rand::rng().fill_bytes(&mut nonce);
    let cipher = Aes128Gcm::new_from_slice(&wrapping_key)
        .map_err(|_| anyhow::anyhow!("invalid AES-128 wrapping key"))?;
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: key,
                aad: &recipient_device_id,
            },
        )
        .map_err(|_| anyhow::anyhow!("static group key wrapping failed"))?;
    let mut package = StaticGroupKeyPackage {
        key_id: key_id(key).to_vec(),
        recipient_device_id,
        ephemeral_public_key: ephemeral_public.to_bytes().to_vec(),
        nonce: nonce.to_vec(),
        ciphertext,
        sender_signing_public_key: identity.signing_public_key().to_vec(),
        signature: Vec::new(),
    };
    package.signature = identity
        .sign_bytes(&package_signing_bytes(group_id, &package))
        .to_vec();
    Ok(package)
}

pub fn unwrap_key(
    identity: &Identity,
    group_id: GroupId,
    package: &StaticGroupKeyPackage,
) -> anyhow::Result<[u8; KEY_LEN]> {
    if package.recipient_device_id != identity.device_id().as_bytes() {
        anyhow::bail!("static group key package is for another device");
    }
    let ephemeral_public: [u8; 32] = package
        .ephemeral_public_key
        .as_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid static group ephemeral key"))?;
    let nonce: [u8; NONCE_LEN] = package
        .nonce
        .as_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid static group wrapping nonce"))?;
    let shared = x25519_dalek::StaticSecret::from(identity.encryption_secret)
        .diffie_hellman(&x25519_dalek::PublicKey::from(ephemeral_public));
    let key_id: [u8; KEY_ID_LEN] = package
        .key_id
        .as_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid static group key ID"))?;
    let wrapping_key = wrapping_key(shared.as_bytes(), group_id, &key_id);
    let cipher = Aes128Gcm::new_from_slice(&wrapping_key)
        .map_err(|_| anyhow::anyhow!("invalid AES-128 wrapping key"))?;
    let key = cipher
        .decrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &package.ciphertext,
                aad: &package.recipient_device_id,
            },
        )
        .map_err(|_| anyhow::anyhow!("static group key unwrap authentication failed"))?;
    key.try_into()
        .map_err(|_| anyhow::anyhow!("invalid static group key length"))
}

pub fn verify_key_package_signature(
    group_id: GroupId,
    package: &StaticGroupKeyPackage,
    signing_public_key: &[u8; 32],
) -> bool {
    let Ok(signature): Result<[u8; 64], _> = package.signature.as_slice().try_into() else {
        return false;
    };
    VerifyingKey::from_bytes(signing_public_key)
        .ok()
        .is_some_and(|key| {
            key.verify(
                &package_signing_bytes(group_id, package),
                &Signature::from_bytes(&signature),
            )
            .is_ok()
        })
}

fn aad(group_id: GroupId, sender_device_id: &str, sequence: u64, key: &[u8; KEY_LEN]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(16 + 8 + sender_device_id.len() + KEY_ID_LEN);
    aad.extend_from_slice(&group_id.to_be_bytes());
    aad.extend_from_slice(&sequence.to_be_bytes());
    aad.extend_from_slice(sender_device_id.as_bytes());
    aad.extend_from_slice(&key_id(key));
    aad
}

fn signing_bytes(group_id: GroupId, payload: &StaticGroupPayload) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(16 + payload.encoded_len());
    bytes.extend_from_slice(&group_id.to_be_bytes());
    let mut unsigned = payload.clone();
    unsigned.signature.clear();
    bytes.extend_from_slice(&unsigned.encode_to_vec());
    bytes
}

fn package_signing_bytes(group_id: GroupId, package: &StaticGroupKeyPackage) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(16 + package.encoded_len());
    bytes.extend_from_slice(&group_id.to_be_bytes());
    let mut unsigned = package.clone();
    unsigned.signature.clear();
    bytes.extend_from_slice(&unsigned.encode_to_vec());
    bytes
}

fn wrapping_key(
    shared_secret: &[u8; 32],
    group_id: GroupId,
    key_id: &[u8; KEY_ID_LEN],
) -> [u8; KEY_LEN] {
    let mut hasher = Sha256::new();
    hasher.update(b"felrax-static-group-key-v1");
    hasher.update(shared_secret);
    hasher.update(group_id.to_be_bytes());
    hasher.update(key_id);
    let digest = hasher.finalize();
    let mut key = [0u8; KEY_LEN];
    key.copy_from_slice(&digest[..KEY_LEN]);
    key
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;

    #[test]
    fn messages_are_independent_and_round_trip() {
        let identity = Identity::generate();
        let key = generate_key();
        let first = encrypt_signed(&identity, &key, 7, 1, b"one").unwrap();
        let second = encrypt_signed(&identity, &key, 7, 2, b"two").unwrap();
        assert_eq!(decrypt(&key, 7, &second).unwrap(), b"two");
        assert_eq!(decrypt(&key, 7, &first).unwrap(), b"one");
        assert!(verify_signature(7, &first, &identity.signing_public_key()));
        assert!(StaticGroupPayload::decode(first.encode_to_vec().as_slice()).is_ok());
    }
}
