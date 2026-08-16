use crate::crypto::{KEY_LEN, XNONCE_LEN, derive_argon2id_key, open_xchacha, seal_xchacha};
use crate::group::GroupId;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::RngCore as _;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

const FORMAT: &str = "felrax-invite";
const VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const AAD: &[u8] = b"felrax-invite-v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InviteKind {
    Qr,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Zeroize)]
pub struct InviteCredentials {
    pub name: String,
    pub passphrase: String,
    #[serde(default)]
    pub traffic_key: String,
    #[serde(default)]
    pub key_epoch: u64,
    pub group_id: GroupId,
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
            passphrase: "permanent-group-secret".to_owned(),
            traffic_key: "random-group-traffic-key".to_owned(),
            key_epoch: 1,
            group_id: 42,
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
        assert!(!encoded.contains("permanent-group-secret"));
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
        assert!(!encoded.contains("permanent-group-secret"));
        assert!(!encoded.contains("48120357"));
        assert_eq!(
            decrypt_invite(&encoded, "", "48120357", InviteKind::Qr, 101),
            Err(InviteError::Expired)
        );

        let mut value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        value["ciphertext"] =
            serde_json::Value::String(format!("{}A", value["ciphertext"].as_str().unwrap()));
        assert!(
            decrypt_invite(
                &serde_json::to_string(&value).unwrap(),
                "",
                "48120357",
                InviteKind::Qr,
                99
            )
            .is_err()
        );
    }
}
