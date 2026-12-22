//! AES-256-GCM group payloads, Ed25519 signatures, and per-recipient key wrapping.
//! Ciphertext authentication binds group, sender, sequence and key ID through
//! GCM AAD. The separate sender signature also covers signed retention metadata.

use crate::{
    felrax_discovery::StaticGroupKeyPackage,
    felrax_message::StaticGroupPayload,
    group::GroupId,
    profile::{Identity, wire_device_id_from_public_key},
};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use hmac::{Hmac, Mac};
use prost::Message;
use rand::RngExt as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop};

pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 12;
pub const KEY_ID_LEN: usize = 8;
pub const STATE_KEY_LEN: usize = 16;

#[derive(Debug, Clone, Default)]
pub struct StateMetadata {
    pub state_key: Option<Vec<u8>>,
    pub expires_at: u64,
    pub state_tombstone: bool,
    pub retain_state_history: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(transparent)]
pub struct SharedGroupKey([u8; KEY_LEN]);

impl SharedGroupKey {
    pub fn generate() -> Self {
        let mut key = [0; KEY_LEN];
        rand::rng().fill(&mut key);
        Self(key)
    }

    pub fn id(&self) -> [u8; KEY_ID_LEN] {
        let digest = Sha256::digest(self.as_bytes());
        let mut id = [0u8; KEY_ID_LEN];
        id.copy_from_slice(&digest[..KEY_ID_LEN]);
        id
    }

    fn encrypt(
        &self,
        group_id: GroupId,
        sender_device_id: &[u8],
        sequence: u64,
        plaintext: &[u8],
    ) -> anyhow::Result<StaticGroupPayload> {
        let mut nonce = [0; NONCE_LEN];
        rand::rng().fill(&mut nonce);
        let nonce = Nonce::from(nonce);
        let cipher = Aes256Gcm::new_from_slice(self.as_bytes())
            .map_err(|_| anyhow::anyhow!("invalid AES-256 static group key"))?;
        let ciphertext = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext,
                    aad: &aad(group_id, sender_device_id, sequence, self),
                },
            )
            .map_err(|_| anyhow::anyhow!("static group encryption failed"))?;
        Ok(StaticGroupPayload {
            key_id: self.id().to_vec(),
            sender_device_id: sender_device_id.to_vec(),
            sequence,
            nonce: nonce.to_vec(),
            ciphertext,
            signature: Vec::new(),
            state_key: Vec::new(),
            expires_at: 0,
            state_tombstone: false,
            retain_state_history: false,
            state_metadata_signed: false,
        })
    }

    pub fn encrypt_signed(
        &self,
        identity: &Identity,
        group_id: GroupId,
        sequence: u64,
        plaintext: &[u8],
    ) -> anyhow::Result<StaticGroupPayload> {
        self.encrypt_signed_with_state(
            identity,
            group_id,
            sequence,
            plaintext,
            StateMetadata::default(),
        )
    }

    pub fn encrypt_signed_with_state(
        &self,
        identity: &Identity,
        group_id: GroupId,
        sequence: u64,
        plaintext: &[u8],
        metadata: StateMetadata,
    ) -> anyhow::Result<StaticGroupPayload> {
        let sender_device_id = wire_device_id_from_public_key(&identity.signing_public_key());
        let mut payload = self.encrypt(group_id, &sender_device_id, sequence, plaintext)?;
        payload.state_key = metadata.state_key.unwrap_or_default();
        payload.expires_at = metadata.expires_at;
        payload.state_tombstone = metadata.state_tombstone;
        payload.retain_state_history = metadata.retain_state_history;
        payload.state_metadata_signed = true;
        payload.signature = identity
            .sign_bytes(&signing_bytes(group_id, &payload))
            .to_vec();
        Ok(payload)
    }

    /// Derive an opaque retained-state slot identifier, not an encryption key. The group ID and
    /// domain label separate identical application labels across groups and uses. Truncation keeps
    /// the outer routing metadata compact.
    pub fn state_key(&self, group_id: GroupId, label: &[u8]) -> anyhow::Result<Vec<u8>> {
        let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(self.as_bytes())
            .map_err(|_| anyhow::anyhow!("invalid state-key HMAC key"))?;
        mac.update(b"felrax-state-key-v1");
        mac.update(&group_id.to_be_bytes());
        mac.update(label);
        Ok(mac.finalize().into_bytes()[..STATE_KEY_LEN].to_vec())
    }

    pub fn discovery_key(&self, group_id: GroupId) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(b"felrax-group-discovery-v1");
        hasher.update(self.as_bytes());
        hasher.update(group_id.to_be_bytes());
        hasher.finalize().into()
    }

    pub fn access_token(&self, group_id: GroupId) -> Vec<u8> {
        let mut hasher = Sha256::new();
        hasher.update(b"felrax-group-access-v1");
        hasher.update(self.as_bytes());
        hasher.update(group_id.to_be_bytes());
        hasher.finalize().to_vec()
    }

    /// Authenticate and decrypt the GCM payload after the caller verifies its sender signature.
    /// Successful GCM decryption proves possession of the shared key; it does not identify which
    /// group member created the message.
    pub fn decrypt(
        &self,
        group_id: GroupId,
        payload: &StaticGroupPayload,
    ) -> anyhow::Result<Vec<u8>> {
        if payload.key_id.as_slice() != self.id() {
            anyhow::bail!("static group key ID mismatch");
        }
        let nonce: [u8; NONCE_LEN] = payload
            .nonce
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid static group nonce"))?;
        let nonce = Nonce::from(nonce);
        let cipher = Aes256Gcm::new_from_slice(self.as_bytes())
            .map_err(|_| anyhow::anyhow!("invalid AES-256 static group key"))?;
        cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: &payload.ciphertext,
                    aad: &aad(group_id, &payload.sender_device_id, payload.sequence, self),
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

    pub fn wrap_for(
        &self,
        identity: &Identity,
        group_id: GroupId,
        recipient_device_id: impl Into<Vec<u8>>,
        recipient_encryption_public_key: &[u8; 32],
    ) -> anyhow::Result<StaticGroupKeyPackage> {
        let recipient_device_id = recipient_device_id.into();
        let mut ephemeral_bytes = [0; 32];
        rand::rng().fill(&mut ephemeral_bytes);
        let ephemeral_secret = x25519_dalek::StaticSecret::from(ephemeral_bytes);
        let ephemeral_public = x25519_dalek::PublicKey::from(&ephemeral_secret);
        let shared = ephemeral_secret.diffie_hellman(&x25519_dalek::PublicKey::from(
            *recipient_encryption_public_key,
        ));
        let wrapping_key = wrapping_key(shared.as_bytes(), group_id, &self.id());
        let mut nonce = [0; NONCE_LEN];
        rand::rng().fill(&mut nonce);
        let nonce = Nonce::from(nonce);
        let cipher = Aes256Gcm::new_from_slice(&wrapping_key)
            .map_err(|_| anyhow::anyhow!("invalid AES-256 wrapping key"))?;
        let ciphertext = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: self.as_bytes(),
                    aad: &recipient_device_id,
                },
            )
            .map_err(|_| anyhow::anyhow!("static group key wrapping failed"))?;
        let mut package = StaticGroupKeyPackage {
            key_id: self.id().to_vec(),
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

    /// Unwrap the recipient's shared group key after invite/package authorization. This checks the
    /// recipient and GCM authentication, but does not call `verify_key_package_signature`. The
    /// invite workflow verifies that signature separately against its authorized sender before
    /// calling this method.
    pub fn unwrap_from(
        identity: &Identity,
        group_id: GroupId,
        package: &StaticGroupKeyPackage,
    ) -> anyhow::Result<Self> {
        if package.recipient_device_id != identity.device_id().as_bytes() {
            anyhow::bail!("static group key package is for another device");
        }
        if package.ciphertext.len() != KEY_LEN + 16 {
            anyhow::bail!("expected a wrapped AES-256 group key with a 16-byte GCM tag");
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
        let nonce = Nonce::from(nonce);
        let cipher = Aes256Gcm::new_from_slice(&wrapping_key)
            .map_err(|_| anyhow::anyhow!("invalid AES-256 wrapping key"))?;
        let key = cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: &package.ciphertext,
                    aad: &package.recipient_device_id,
                },
            )
            .map_err(|_| anyhow::anyhow!("static group key unwrap authentication failed"))?;
        key.try_into()
            .map(Self)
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

    fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

fn aad(group_id: GroupId, sender_device_id: &[u8], sequence: u64, key: &SharedGroupKey) -> Vec<u8> {
    let mut aad = Vec::with_capacity(16 + 8 + sender_device_id.len() + KEY_ID_LEN);
    aad.extend_from_slice(&group_id.to_be_bytes());
    aad.extend_from_slice(&sequence.to_be_bytes());
    aad.extend_from_slice(sender_device_id);
    aad.extend_from_slice(&key.id());
    aad
}

fn signing_bytes(group_id: GroupId, payload: &StaticGroupPayload) -> Vec<u8> {
    // Serialize exactly the transmitted fields with the signature removed. The
    // group prefix prevents moving a signed payload into another group's envelope.
    let mut bytes = Vec::with_capacity(16 + payload.encoded_len());
    bytes.extend_from_slice(&group_id.to_be_bytes());
    let mut unsigned = payload.clone();
    unsigned.signature.clear();
    if !unsigned.state_metadata_signed {
        unsigned.state_key.clear();
        unsigned.expires_at = 0;
        unsigned.state_tombstone = false;
        unsigned.retain_state_history = false;
    }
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
    hasher.update(b"felrax-static-group-key-v2");
    hasher.update(shared_secret);
    hasher.update(group_id.to_be_bytes());
    hasher.update(key_id);
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::{
        Identity, KEY_ID_LEN, STATE_KEY_LEN, SharedGroupKey, StateMetadata, StaticGroupPayload,
    };
    use prost::Message;

    #[test]
    fn group_keys_require_256_bits() {
        let key = SharedGroupKey::generate();
        assert_eq!(key.as_bytes().len(), 32);
        assert!(serde_json::from_value::<SharedGroupKey>(serde_json::json!(vec![0; 16])).is_err());
        let recipient = Identity::generate();
        let mut package = key
            .wrap_for(
                &Identity::generate(),
                7,
                recipient.device_id().as_bytes().to_vec(),
                &recipient.encryption_public_key(),
            )
            .unwrap();
        assert_eq!(package.ciphertext.len(), 48);
        assert!(SharedGroupKey::unwrap_from(&recipient, 7, &package).unwrap() == key);
        package.ciphertext.truncate(32);
        assert!(SharedGroupKey::unwrap_from(&recipient, 7, &package).is_err());
    }

    #[test]
    fn messages_round_trip_out_of_order() {
        let identity = Identity::generate();
        let key = SharedGroupKey::generate();
        let first = key.encrypt_signed(&identity, 7, 1, b"one").unwrap();
        let second = key.encrypt_signed(&identity, 7, 2, b"two").unwrap();
        assert_eq!(key.decrypt(7, &second).unwrap(), b"two");
        assert_eq!(key.decrypt(7, &first).unwrap(), b"one");
        assert!(SharedGroupKey::verify_signature(
            7,
            &first,
            &identity.signing_public_key()
        ));
        assert_eq!(first.sender_device_id.len(), 16);
        assert!(StaticGroupPayload::decode(first.encode_to_vec().as_slice()).is_ok());
    }

    #[test]
    fn current_state_metadata_is_signature_protected() {
        let identity = Identity::generate();
        let key = SharedGroupKey::generate();
        let payload = key
            .encrypt_signed_with_state(
                &identity,
                7,
                1,
                b"pli",
                StateMetadata {
                    state_key: Some(vec![1; 32]),
                    expires_at: 1_000,
                    retain_state_history: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(SharedGroupKey::verify_signature(
            7,
            &payload,
            &identity.signing_public_key()
        ));
        let mut tampered = payload.clone();
        tampered.state_key[0] ^= 1;
        assert!(!SharedGroupKey::verify_signature(
            7,
            &tampered,
            &identity.signing_public_key()
        ));
        tampered = payload;
        tampered.retain_state_history = false;
        assert!(!SharedGroupKey::verify_signature(
            7,
            &tampered,
            &identity.signing_public_key()
        ));
    }

    #[test]
    fn state_keys_are_compact_but_key_rotation_identity_stays_separate() {
        let key = SharedGroupKey::generate();
        let state_key = key.state_key(7, b"pli:device").unwrap();

        assert_eq!(state_key.len(), STATE_KEY_LEN);
        assert_eq!(key.id().len(), KEY_ID_LEN);
        assert_ne!(state_key, key.id());
    }
}
