use super::EnvelopeError;
use crate::{
    felrax_message::{
        EncryptedPayload, Envelope,
        command::Cmd,
        envelope::{self, Body},
        event::Ev,
    },
    map::PLI_REMOVE_AFTER_SECS,
};
use argon2::Argon2;
use blake2::{Blake2s256, Digest as _};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead as _, KeyInit as _},
};
use prost::Message as _;
use rand::RngCore as _;
use std::{
    collections::HashMap,
    sync::{LazyLock, RwLock},
};

const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;
static KEY_CACHE: LazyLock<RwLock<HashMap<(u32, String), [u8; KEY_LEN]>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

pub fn encrypt_group_envelope(
    envelope: Envelope,
    passphrase: &str,
) -> Result<Envelope, EnvelopeError> {
    let key = derive_key(passphrase, envelope.group)?;
    let cipher = XChaCha20Poly1305::new((&key).into());
    let mut nonce = [0u8; NONCE_LEN];
    rand::rng().fill_bytes(&mut nonce);
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            envelope.encode_to_vec().as_ref(),
        )
        .map_err(|_| EnvelopeError::Encrypt)?;
    let snapshot = snapshot_metadata(&envelope, &key);

    Ok(Envelope {
        version: envelope.version,
        uid: envelope.uid,
        ts: envelope.ts,
        sender_uid: envelope.sender_uid,
        group: envelope.group,
        body: Some(envelope::Body::Encrypted(EncryptedPayload {
            nonce: nonce.to_vec(),
            ciphertext,
            snapshot_key: snapshot.key,
            snapshot_visible: snapshot.visible,
            expires_at: snapshot.expires_at,
        })),
    })
}

#[derive(Default)]
struct SnapshotMetadata {
    key: Vec<u8>,
    visible: bool,
    expires_at: u64,
}

fn snapshot_metadata(envelope: &Envelope, key: &[u8; KEY_LEN]) -> SnapshotMetadata {
    let (kind, uid, visible, expires_at) = match envelope.body.as_ref() {
        Some(Body::Command(command)) => match command.cmd.as_ref() {
            Some(Cmd::AddFeature(add)) => {
                let Some(feature) = add.feature.as_ref() else {
                    return SnapshotMetadata::default();
                };
                (b'F', feature.uid.as_str(), true, 0)
            }
            Some(Cmd::UpdateFeature(update)) => {
                let Some(feature) = update.feature.as_ref() else {
                    return SnapshotMetadata::default();
                };
                (b'F', feature.uid.as_str(), true, 0)
            }
            Some(Cmd::RemoveFeature(remove)) => (b'F', remove.uid.as_str(), false, 0),
            Some(Cmd::UpdatePli(update)) => {
                let Some(pli) = update.location.as_ref() else {
                    return SnapshotMetadata::default();
                };
                (
                    b'P',
                    pli.uid.as_str(),
                    true,
                    pli.ts.saturating_add(PLI_REMOVE_AFTER_SECS),
                )
            }
            _ => return SnapshotMetadata::default(),
        },
        Some(Body::Event(event)) => match event.ev.as_ref() {
            Some(Ev::FeatureAdded(add)) => {
                let Some(feature) = add.feature.as_ref() else {
                    return SnapshotMetadata::default();
                };
                (b'F', feature.uid.as_str(), true, 0)
            }
            Some(Ev::FeatureUpdated(update)) => {
                let Some(feature) = update.feature.as_ref() else {
                    return SnapshotMetadata::default();
                };
                (b'F', feature.uid.as_str(), true, 0)
            }
            Some(Ev::FeatureRemoved(remove)) => (b'F', remove.uid.as_str(), false, 0),
            Some(Ev::PliUpdated(update)) => {
                let Some(pli) = update.location.as_ref() else {
                    return SnapshotMetadata::default();
                };
                (
                    b'P',
                    pli.uid.as_str(),
                    true,
                    pli.ts.saturating_add(PLI_REMOVE_AFTER_SECS),
                )
            }
            _ => return SnapshotMetadata::default(),
        },
        _ => return SnapshotMetadata::default(),
    };
    let mut digest = Blake2s256::new();
    digest.update(key);
    digest.update([kind]);
    digest.update(uid.as_bytes());
    SnapshotMetadata {
        key: digest.finalize().to_vec(),
        visible,
        expires_at,
    }
}

pub fn decrypt_group_envelope(
    outer: &Envelope,
    passphrase: &str,
) -> Result<Envelope, EnvelopeError> {
    let Some(envelope::Body::Encrypted(payload)) = outer.body.as_ref() else {
        return Err(EnvelopeError::InvalidBody);
    };
    let nonce: [u8; NONCE_LEN] = payload
        .nonce
        .as_slice()
        .try_into()
        .map_err(|_| EnvelopeError::InvalidNonce)?;
    let key = derive_key(passphrase, outer.group)?;
    let cipher = XChaCha20Poly1305::new((&key).into());
    let plaintext = cipher
        .decrypt(XNonce::from_slice(&nonce), payload.ciphertext.as_ref())
        .map_err(|_| EnvelopeError::Decrypt)?;
    let inner = Envelope::decode(plaintext.as_slice())
        .map_err(|err| EnvelopeError::Decode(err.to_string()))?;

    if inner.version != outer.version
        || inner.uid != outer.uid
        || inner.ts != outer.ts
        || inner.sender_uid != outer.sender_uid
        || inner.group != outer.group
        || matches!(inner.body, Some(envelope::Body::Encrypted(_)))
    {
        return Err(EnvelopeError::MetadataMismatch);
    }

    Ok(inner)
}

fn derive_key(passphrase: &str, group: u32) -> Result<[u8; KEY_LEN], EnvelopeError> {
    let cache_key = (group, passphrase.to_owned());
    if let Ok(cache) = KEY_CACHE.read()
        && let Some(key) = cache.get(&cache_key)
    {
        return Ok(*key);
    }

    let mut salt = [0u8; 16];
    salt[..12].copy_from_slice(b"felrax-group");
    salt[12..].copy_from_slice(&group.to_le_bytes());
    let mut key = [0u8; KEY_LEN];
    Argon2::default()
        .hash_password_into(passphrase.as_bytes(), &salt, &mut key)
        .map_err(|_| EnvelopeError::Encrypt)?;
    if let Ok(mut cache) = KEY_CACHE.write() {
        cache.insert(cache_key, key);
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        envelope::EnvelopeBuilder,
        felrax_message::{Command, command::Cmd},
        profile::Identity,
    };

    #[test]
    fn encrypted_round_trip_and_wrong_key_rejected() {
        let identity = Identity::generate();
        let original = EnvelopeBuilder::command(
            &identity,
            42,
            Command {
                cmd: Some(Cmd::RemoveFeature(crate::felrax_message::RemoveFeature {
                    uid: "feature-1".into(),
                })),
            },
        );
        let encrypted =
            encrypt_group_envelope(original.clone(), "correct horse battery staple").unwrap();

        assert!(matches!(encrypted.body, Some(envelope::Body::Encrypted(_))));
        assert_eq!(
            decrypt_group_envelope(&encrypted, "correct horse battery staple").unwrap(),
            original
        );
        assert!(decrypt_group_envelope(&encrypted, "wrong passphrase").is_err());
    }
}
