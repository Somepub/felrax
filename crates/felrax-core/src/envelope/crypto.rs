use super::EnvelopeError;
use crate::{
    crypto::{KEY_LEN, XNONCE_LEN, derive_argon2id_key, open_xchacha, seal_xchacha},
    felrax_message::{
        EncryptedEnvelopeContent, EncryptedPayload, Envelope, command::Cmd, envelope,
    },
    group::{GroupId, decode_group_id, encode_group_id},
    map::PLI_REMOVE_AFTER_SECS,
};
use blake2::{Blake2s256, Digest as _};
use prost::Message as _;
use std::{
    collections::HashMap,
    sync::{LazyLock, RwLock},
};
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

#[derive(Hash, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
struct GroupKeyCacheId {
    group: GroupId,
    passphrase_fingerprint: [u8; 32],
}

static KEY_CACHE: LazyLock<RwLock<HashMap<GroupKeyCacheId, Zeroizing<[u8; KEY_LEN]>>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

pub fn encrypt_group_envelope(
    content: EncryptedEnvelopeContent,
    version: i32,
    group: GroupId,
    passphrase: &str,
) -> Result<Envelope, EnvelopeError> {
    let key = derive_key(passphrase, group)?;
    let transport_uid = Uuid::new_v4().as_bytes().to_vec();
    let snapshot = snapshot_metadata(&content, &key);
    let aad = envelope_aad(
        version,
        &encode_group_id(group),
        &transport_uid,
        &snapshot.key,
        snapshot.visible,
        snapshot.expires_at,
    );
    let plaintext = Zeroizing::new(content.encode_to_vec());
    let (nonce, ciphertext) =
        seal_xchacha(&key, &plaintext, &aad).map_err(|_| EnvelopeError::Encrypt)?;

    Ok(Envelope {
        version,
        transport_uid,
        group_id: encode_group_id(group),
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

fn snapshot_metadata(content: &EncryptedEnvelopeContent, key: &[u8; KEY_LEN]) -> SnapshotMetadata {
    let (kind, uid, visible, expires_at) = match content.command.as_ref() {
        Some(command) => match command.cmd.as_ref() {
            Some(Cmd::AddFeature(add)) => {
                let Some(feature) = add.feature.as_ref() else {
                    return SnapshotMetadata::default();
                };
                (b'F', feature.uid.as_bytes(), true, 0)
            }
            Some(Cmd::UpdateFeature(update)) => {
                let Some(feature) = update.feature.as_ref() else {
                    return SnapshotMetadata::default();
                };
                (b'F', feature.uid.as_bytes(), true, 0)
            }
            Some(Cmd::RemoveFeature(remove)) => (b'F', remove.uid.as_bytes(), false, 0),
            Some(Cmd::UpdatePli(update)) => {
                let Some(pli) = update.location.as_ref() else {
                    return SnapshotMetadata::default();
                };
                (
                    b'P',
                    content.signer_public_key.as_slice(),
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
    digest.update(uid);
    let digest = digest.finalize();
    SnapshotMetadata {
        key: digest[..16].to_vec(),
        visible,
        expires_at,
    }
}

pub fn decrypt_group_envelope(
    outer: &Envelope,
    passphrase: &str,
) -> Result<EncryptedEnvelopeContent, EnvelopeError> {
    let Some(envelope::Body::Encrypted(payload)) = outer.body.as_ref() else {
        return Err(EnvelopeError::InvalidBody);
    };
    let nonce: [u8; XNONCE_LEN] = payload
        .nonce
        .as_slice()
        .try_into()
        .map_err(|_| EnvelopeError::InvalidNonce)?;
    let group = decode_group_id(&outer.group_id).ok_or(EnvelopeError::InvalidGroup)?;
    let key = derive_key(passphrase, group)?;
    let aad = envelope_aad(
        outer.version,
        &outer.group_id,
        &outer.transport_uid,
        &payload.snapshot_key,
        payload.snapshot_visible,
        payload.expires_at,
    );
    let plaintext = Zeroizing::new(
        open_xchacha(&key, &nonce, &payload.ciphertext, &aad)
            .map_err(|_| EnvelopeError::Decrypt)?,
    );
    let content = EncryptedEnvelopeContent::decode(plaintext.as_slice())
        .map_err(|err| EnvelopeError::Decode(err.to_string()))?;

    if content.signer_public_key.is_empty()
        || content.signature.is_empty()
        || content.sequence == 0
        || content.command.is_none()
    {
        return Err(EnvelopeError::MetadataMismatch);
    }

    Ok(content)
}

fn envelope_aad(
    version: i32,
    group: &[u8],
    transport_uid: &[u8],
    snapshot_key: &[u8],
    snapshot_visible: bool,
    expires_at: u64,
) -> Vec<u8> {
    let mut aad =
        Vec::with_capacity(4 + group.len() + transport_uid.len() + snapshot_key.len() + 9);
    aad.extend_from_slice(&version.to_be_bytes());
    aad.extend_from_slice(group);
    aad.extend_from_slice(transport_uid);
    aad.extend_from_slice(snapshot_key);
    aad.push(u8::from(snapshot_visible));
    aad.extend_from_slice(&expires_at.to_be_bytes());
    aad
}

fn derive_key(passphrase: &str, group: GroupId) -> Result<Zeroizing<[u8; KEY_LEN]>, EnvelopeError> {
    let passphrase_fingerprint: [u8; 32] = Blake2s256::digest(passphrase.as_bytes()).into();
    let cache_key = GroupKeyCacheId {
        group,
        passphrase_fingerprint,
    };
    if let Ok(cache) = KEY_CACHE.read()
        && let Some(key) = cache.get(&cache_key)
    {
        return Ok(Zeroizing::new(**key));
    }

    let mut salt_material = Blake2s256::new();
    salt_material.update(b"felrax-group-v1");
    salt_material.update(group.to_be_bytes());
    let digest = salt_material.finalize();
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&digest[..16]);
    let key = derive_argon2id_key(passphrase.as_bytes(), &salt, 19 * 1024, 2, 1)
        .map_err(|_| EnvelopeError::Encrypt)?;
    if let Ok(mut cache) = KEY_CACHE.write() {
        cache.insert(cache_key, Zeroizing::new(*key));
    }
    Ok(key)
}

pub(crate) fn forget_group_key(group: GroupId) {
    if let Ok(mut cache) = KEY_CACHE.write() {
        cache.retain(|cache_id, _| cache_id.group != group);
    }
}

pub(crate) fn clear_group_key_cache() {
    if let Ok(mut cache) = KEY_CACHE.write() {
        cache.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        envelope::EnvelopeBuilder,
        felrax_message::{Command, Version, command::Cmd},
        platform::gps::GpsLocation,
        profile::Identity,
    };

    #[test]
    fn encrypted_round_trip_and_wrong_key_rejected() {
        let identity = Identity::generate();
        let original = EnvelopeBuilder::command(
            &identity,
            42,
            1,
            Command {
                cmd: Some(Cmd::RemoveFeature(crate::felrax_message::RemoveFeature {
                    uid: "feature-1".into(),
                })),
            },
        );
        let encrypted = encrypt_group_envelope(
            original.clone(),
            Version::Version1.into(),
            42,
            "correct horse battery staple",
        )
        .unwrap();

        assert!(matches!(encrypted.body, Some(envelope::Body::Encrypted(_))));
        assert_eq!(encrypted.transport_uid.len(), 16);
        let Some(envelope::Body::Encrypted(payload)) = encrypted.body.as_ref() else {
            unreachable!();
        };
        assert_eq!(payload.snapshot_key.len(), 16);
        assert_eq!(
            decrypt_group_envelope(&encrypted, "correct horse battery staple").unwrap(),
            original
        );
        assert!(decrypt_group_envelope(&encrypted, "wrong passphrase").is_err());

        let mut rerouted = encrypted;
        rerouted.transport_uid.push(b'x');
        assert!(decrypt_group_envelope(&rerouted, "correct horse battery staple").is_err());
    }

    #[test]
    fn encrypted_pli_uses_compact_wire_metadata() {
        let identity = Identity::generate();
        let content = EnvelopeBuilder::pli_command(
            &identity,
            42,
            1,
            &GpsLocation {
                latitude: 59.437,
                longitude: 24.7536,
                timestamp: 1_785_000_000,
                ..GpsLocation::default()
            },
        );
        let encrypted = encrypt_group_envelope(
            content,
            Version::Version1.into(),
            42,
            "correct horse battery staple",
        )
        .unwrap();

        assert_eq!(encrypted.transport_uid.len(), 16);
        assert!(encrypted.encoded_len() < 320, "{}", encrypted.encoded_len());
    }
}
