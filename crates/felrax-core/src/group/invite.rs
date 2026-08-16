use crate::crypto::{derive_argon2id_key, open_xchacha, seal_xchacha, KEY_LEN, XNONCE_LEN};
use crate::group::{GroupId, GroupMember};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use blake2::{Blake2s256, Digest as _};
use rand::RngCore as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, Zeroizing};

const FORMAT: &str = "felrax-invite";
const VERSION: u8 = 2;
const SALT_LEN: usize = 16;
const AAD: &[u8] = b"felrax-invite-v2";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InviteKind {
    Qr,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Zeroize)]
pub struct InviteCredentials {
    pub name: String,
    pub traffic_key: String,
    #[serde(default)]
    pub key_epoch: u64,
    pub group_id: GroupId,
    #[serde(default)]
    pub owner_device_id: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub members: BTreeMap<String, GroupMember>,
    pub invite_id: String,
    pub issued_at: u64,
    pub expires_at: u64,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum InviteError {
    #[error("invalid Felrax invite")]
    InvalidFormat,
    #[error("invite type does not match")]
    WrongKind,
    #[error("incorrect password or PIN")]
    Decrypt,
    #[error("invite has expired")]
    Expired,
    #[error("unable to encrypt invite")]
    Encrypt,
    #[error("invite password or PIN does not meet security requirements")]
    WeakSecret,
    #[error("nearby invitation could not be protected")]
    DirectEncrypt,
}

#[derive(Serialize, Deserialize)]
struct DirectInvite {
    format: String,
    version: u8,
    ephemeral_public_key: [u8; 32],
    nonce: [u8; XNONCE_LEN],
    ciphertext: Vec<u8>,
}

pub fn encrypt_direct_invite(
    credentials: &InviteCredentials,
    recipient_public_key: [u8; 32],
) -> Result<String, InviteError> {
    let mut secret = [0u8; 32];
    rand::rng().fill_bytes(&mut secret);
    let ephemeral = StaticSecret::from(secret);
    let ephemeral_public_key = PublicKey::from(&ephemeral).to_bytes();
    let shared = ephemeral.diffie_hellman(&PublicKey::from(recipient_public_key));
    let key: [u8; KEY_LEN] =
        Blake2s256::digest([b"felrax-nearby-invite-v1".as_slice(), shared.as_bytes()].concat())
            .into();
    let plaintext =
        Zeroizing::new(serde_json::to_vec(credentials).map_err(|_| InviteError::DirectEncrypt)?);
    let (nonce, ciphertext) = seal_xchacha(&key, &plaintext, b"felrax-nearby-invite-v1")
        .map_err(|_| InviteError::DirectEncrypt)?;
    serde_json::to_string(&DirectInvite {
        format: "felrax-nearby-invite".to_owned(),
        version: 1,
        ephemeral_public_key,
        nonce,
        ciphertext,
    })
    .map_err(|_| InviteError::DirectEncrypt)
}

pub fn decrypt_direct_invite(
    encoded: &str,
    identity: &crate::profile::Identity,
    now: u64,
) -> Result<InviteCredentials, InviteError> {
    let invite: DirectInvite =
        serde_json::from_str(encoded).map_err(|_| InviteError::InvalidFormat)?;
    if invite.format != "felrax-nearby-invite" || invite.version != 1 {
        return Err(InviteError::InvalidFormat);
    }
    let shared = identity
        .encryption_private_key()
        .diffie_hellman(&PublicKey::from(invite.ephemeral_public_key));
    let key: [u8; KEY_LEN] =
        Blake2s256::digest([b"felrax-nearby-invite-v1".as_slice(), shared.as_bytes()].concat())
            .into();
    let plaintext = Zeroizing::new(
        open_xchacha(
            &key,
            &invite.nonce,
            &invite.ciphertext,
            b"felrax-nearby-invite-v1",
        )
        .map_err(|_| InviteError::Decrypt)?,
    );
    let credentials: InviteCredentials =
        serde_json::from_slice(&plaintext).map_err(|_| InviteError::InvalidFormat)?;
    if credentials.expires_at != 0 && now > credentials.expires_at {
        return Err(InviteError::Expired);
    }
    Ok(credentials)
}

#[derive(Serialize, Deserialize)]
struct EncryptedInvite {
    format: String,
    version: u8,
    kind: InviteKind,
    salt: String,
    nonce: String,
    ciphertext: String,
}

pub fn invite_kind(encoded: &str) -> Result<InviteKind, InviteError> {
    let container: EncryptedInvite =
        serde_json::from_str(encoded).map_err(|_| InviteError::InvalidFormat)?;
    validate_container(&container)?;
    Ok(container.kind)
}

pub fn encrypt_invite(
    credentials: &InviteCredentials,
    password: &str,
    pin: &str,
    kind: InviteKind,
) -> Result<String, InviteError> {
    if pin.len() != 8 || !pin.chars().all(|character| character.is_ascii_digit()) {
        return Err(InviteError::WeakSecret);
    }
    if kind == InviteKind::File && password.chars().count() < 16 {
        return Err(InviteError::WeakSecret);
    }

    let mut salt = [0u8; SALT_LEN];
    rand::rng().fill_bytes(&mut salt);

    let key = derive_key(password, pin, kind, &salt).map_err(|_| InviteError::Encrypt)?;
    let plaintext =
        Zeroizing::new(serde_json::to_vec(credentials).map_err(|_| InviteError::Encrypt)?);
    let (nonce, ciphertext) =
        seal_xchacha(&key, &plaintext, AAD).map_err(|_| InviteError::Encrypt)?;

    serde_json::to_string(&EncryptedInvite {
        format: FORMAT.to_owned(),
        version: VERSION,
        kind,
        salt: URL_SAFE_NO_PAD.encode(salt),
        nonce: URL_SAFE_NO_PAD.encode(nonce),
        ciphertext: URL_SAFE_NO_PAD.encode(ciphertext),
    })
    .map_err(|_| InviteError::Encrypt)
}

pub fn decrypt_invite(
    encoded: &str,
    password: &str,
    pin: &str,
    expected_kind: InviteKind,
    now: u64,
) -> Result<InviteCredentials, InviteError> {
    if pin.len() != 8 || !pin.chars().all(|character| character.is_ascii_digit()) {
        return Err(InviteError::Decrypt);
    }
    if expected_kind == InviteKind::File && password.chars().count() < 16 {
        return Err(InviteError::Decrypt);
    }

    let container: EncryptedInvite =
        serde_json::from_str(encoded).map_err(|_| InviteError::InvalidFormat)?;
    validate_container(&container)?;
    if container.kind != expected_kind {
        return Err(InviteError::WrongKind);
    }

    let salt = decode_exact::<SALT_LEN>(&container.salt)?;
    let nonce = decode_exact::<XNONCE_LEN>(&container.nonce)?;
    let ciphertext = URL_SAFE_NO_PAD
        .decode(&container.ciphertext)
        .map_err(|_| InviteError::InvalidFormat)?;
    let key = derive_key(password, pin, expected_kind, &salt).map_err(|_| InviteError::Decrypt)?;
    let plaintext = Zeroizing::new(
        open_xchacha(&key, &nonce, &ciphertext, AAD).map_err(|_| InviteError::Decrypt)?,
    );
    let credentials: InviteCredentials =
        serde_json::from_slice(&plaintext).map_err(|_| InviteError::InvalidFormat)?;

    if credentials.expires_at != 0 && now > credentials.expires_at {
        return Err(InviteError::Expired);
    }
    Ok(credentials)
}

fn validate_container(container: &EncryptedInvite) -> Result<(), InviteError> {
    if container.format != FORMAT || container.version != VERSION {
        return Err(InviteError::InvalidFormat);
    }
    Ok(())
}

fn decode_exact<const N: usize>(value: &str) -> Result<[u8; N], InviteError> {
    URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| InviteError::InvalidFormat)?
        .try_into()
        .map_err(|_| InviteError::InvalidFormat)
}

fn derive_key(
    password: &str,
    pin: &str,
    kind: InviteKind,
    salt: &[u8; SALT_LEN],
) -> Result<Zeroizing<[u8; KEY_LEN]>, ()> {
    let mut secret = Zeroizing::new(Vec::with_capacity(password.len() + pin.len() + 16));
    secret.extend_from_slice(match kind {
        InviteKind::Qr => b"qr\0",
        InviteKind::File => b"file\0",
    });
    secret.extend_from_slice(password.as_bytes());
    secret.push(0);
    secret.extend_from_slice(pin.as_bytes());
    derive_argon2id_key(&secret, salt, 19 * 1024, 2, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credentials(expiry: u64) -> InviteCredentials {
        InviteCredentials {
            name: "Alpha".to_owned(),
            traffic_key: "random-group-traffic-key".to_owned(),
            key_epoch: 1,
            group_id: 42,
            owner_device_id: "owner".to_owned(),
            members: BTreeMap::new(),
            invite_id: "invite-1".to_owned(),
            issued_at: 1,
            expires_at: expiry,
        }
    }

    #[test]
    fn encrypted_file_contains_no_credentials_and_requires_both_secrets() {
        let original = credentials(0);
        let encoded = encrypt_invite(
            &original,
            "strong export password",
            "48120357",
            InviteKind::File,
        )
        .unwrap();
        assert!(!encoded.contains("Alpha"));
        assert!(!encoded.contains("random-group-traffic-key"));
        assert!(!encoded.contains("48120357"));
        assert_eq!(
            decrypt_invite(
                &encoded,
                "strong export password",
                "48120357",
                InviteKind::File,
                10
            )
            .unwrap(),
            original
        );
        assert_eq!(
            decrypt_invite(
                &encoded,
                "wrong export password",
                "48120357",
                InviteKind::File,
                10
            ),
            Err(InviteError::Decrypt)
        );
        assert_eq!(
            decrypt_invite(
                &encoded,
                "strong export password",
                "00000000",
                InviteKind::File,
                10
            ),
            Err(InviteError::Decrypt)
        );
    }

    #[test]
    fn qr_expiry_is_authenticated_and_enforced() {
        let encoded = encrypt_invite(&credentials(100), "", "48120357", InviteKind::Qr).unwrap();
        assert!(!encoded.contains("Alpha"));
        assert!(!encoded.contains("random-group-traffic-key"));
        assert!(!encoded.contains("48120357"));
        assert_eq!(
            decrypt_invite(&encoded, "", "48120357", InviteKind::Qr, 101),
            Err(InviteError::Expired)
        );

        let mut value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        value["ciphertext"] =
            serde_json::Value::String(format!("{}A", value["ciphertext"].as_str().unwrap()));
        assert!(decrypt_invite(
            &serde_json::to_string(&value).unwrap(),
            "",
            "48120357",
            InviteKind::Qr,
            99
        )
        .is_err());
    }

    #[test]
    fn nearby_invite_is_bound_to_the_recipient_device() {
        let recipient = crate::profile::Identity::generate();
        let other = crate::profile::Identity::generate();
        let original = credentials(100);
        let encoded = encrypt_direct_invite(&original, recipient.encryption_public_key()).unwrap();
        assert!(!encoded.contains("Alpha"));
        assert!(!encoded.contains("random-group-traffic-key"));
        assert_eq!(
            decrypt_direct_invite(&encoded, &recipient, 50).unwrap(),
            original
        );
        assert_eq!(
            decrypt_direct_invite(&encoded, &other, 50),
            Err(InviteError::Decrypt)
        );
        assert_eq!(
            decrypt_direct_invite(&encoded, &recipient, 101),
            Err(InviteError::Expired)
        );
    }
}
