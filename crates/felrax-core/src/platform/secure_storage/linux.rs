//! Linux secure credential storage.

#[cfg(feature = "flathub")]
pub(super) mod portal;

use aes_gcm::{
    Aes256Gcm, Nonce as AesNonce,
    aead::{Aead as AesAead, KeyInit as AesKeyInit, Payload as AesPayload},
};
use rand::RngExt as _;
use std::{fs, io::Write, path::PathBuf};
use zeroize::Zeroizing;

const SERVICE: &str = "felrax";
const ACCOUNT: &str = "profile-protection-key-v1";
const AAD: &[u8] = b"felrax.profile";
const VERSION: u8 = 1;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const HEADER_LEN: usize = 1 + 1 + NONCE_LEN;

#[derive(Clone, Copy)]
enum KeySource {
    Keyring = 0,
    File = 1,
    #[cfg(feature = "flathub")]
    Portal = 2,
}

pub(super) fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let (key, source) = load_or_create_key()?;
    let cipher = cipher(&key)?;
    let mut nonce = [0_u8; NONCE_LEN];
    rand::rng().fill(&mut nonce);
    let nonce = AesNonce::from(nonce);
    let ciphertext = cipher
        .encrypt(
            &nonce,
            AesPayload {
                msg: plaintext,
                aad: AAD,
            },
        )
        .map_err(|_| "Unable to encrypt the Linux profile".to_owned())?;
    let mut output = Vec::with_capacity(HEADER_LEN + ciphertext.len());

    output.push(VERSION);
    output.push(source as u8);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&ciphertext);
    Ok(output)
}

pub(super) fn unprotect(protected: &[u8]) -> Result<Vec<u8>, String> {
    let version = *protected
        .first()
        .ok_or_else(|| "Protected Linux profile is truncated".to_owned())?;
    if version != VERSION {
        return Err(format!("Unsupported Linux profile version {version}"));
    }
    if protected.len() < HEADER_LEN + TAG_LEN {
        return Err("Protected Linux profile is truncated".to_owned());
    }
    let source = match protected[1] {
        0 => KeySource::Keyring,
        1 => KeySource::File,
        #[cfg(feature = "flathub")]
        2 => KeySource::Portal,
        _ => return Err("Protected Linux profile has an invalid key source".to_owned()),
    };
    let key = load_key(source)?;
    decrypt(&key, &protected[2..HEADER_LEN], &protected[HEADER_LEN..])
}

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, ACCOUNT)
        .map_err(|error| format!("Unable to open the Linux keyring: {error}"))
}

fn load_key(source: KeySource) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    #[cfg(feature = "flathub")]
    if portal::enabled() != matches!(source, KeySource::Portal) {
        return Err(
            "The profile key source does not match the Flatpak Secret portal environment".into(),
        );
    }
    match source {
        #[cfg(feature = "flathub")]
        KeySource::Portal => portal::key(),
        KeySource::Keyring => keyring_load_key(),
        KeySource::File => file_load_key(),
    }
}

fn load_or_create_key() -> Result<(Zeroizing<[u8; KEY_LEN]>, KeySource), String> {
    #[cfg(feature = "flathub")]
    if portal::enabled() {
        return portal::key().map(|key| (key, KeySource::Portal));
    }
    match keyring_load_or_create_key() {
        Ok(key) => Ok((key, KeySource::Keyring)),
        Err(keyring_error) => {
            log::warn!(
                "Linux keyring is unavailable ({keyring_error}); falling back to a local key file for profile protection"
            );
            file_load_or_create_key().map(|key| (key, KeySource::File))
        }
    }
}

fn keyring_load_key() -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let secret = Zeroizing::new(
        entry()?
            .get_secret()
            .map_err(|error| format!("Unable to read the Linux profile key: {error}"))?,
    );
    parse_key(&secret)
}

fn keyring_load_or_create_key() -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let keyring_entry = entry()?;

    match keyring_entry.get_secret() {
        Ok(secret) => parse_key(&Zeroizing::new(secret)),
        Err(keyring::Error::NoEntry) => {
            let mut key = Zeroizing::new([0_u8; KEY_LEN]);
            rand::rng().fill(key.as_mut());
            keyring_entry
                .set_secret(key.as_ref())
                .map_err(|error| format!("Unable to store the Linux profile key: {error}"))?;
            Ok(key)
        }
        Err(error) => Err(format!("Unable to read the Linux profile key: {error}")),
    }
}

fn fallback_key_file() -> Result<PathBuf, String> {
    let base = std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .map_err(|_| "Neither XDG_DATA_HOME nor HOME is set".to_owned())?;
    Ok(base.join("felrax").join("linux-profile-key"))
}

fn file_load_key() -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let path = fallback_key_file()?;
    let secret = Zeroizing::new(
        fs::read(&path).map_err(|error| format!("Unable to read {}: {error}", path.display()))?,
    );
    parse_key(&secret)
}

fn file_load_or_create_key() -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let path = fallback_key_file()?;
    match fs::read(&path) {
        Ok(secret) => return parse_key(&Zeroizing::new(secret)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Unable to read {}: {error}", path.display())),
    }

    let mut key = Zeroizing::new([0_u8; KEY_LEN]);
    rand::rng().fill(key.as_mut());

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Unable to create {}: {error}", parent.display()))?;
    }

    write_key_file(&path, key.as_ref())?;

    Ok(key)
}

#[cfg(unix)]
fn write_key_file(path: &PathBuf, key: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    if let Some(parent) = path.parent() {
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("Unable to protect {}: {error}", parent.display()))?;
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| format!("Unable to create {}: {error}", path.display()))?;
    file.write_all(key)
        .map_err(|error| format!("Unable to write {}: {error}", path.display()))?;
    file.sync_all()
        .map_err(|error| format!("Unable to sync {}: {error}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("Unable to protect {}: {error}", path.display()))
}

fn parse_key(secret: &[u8]) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let key: [u8; KEY_LEN] = secret.try_into().map_err(|_| {
        format!(
            "Linux profile key has invalid length {}, expected {KEY_LEN}",
            secret.len()
        )
    })?;
    Ok(Zeroizing::new(key))
}

fn cipher(key: &[u8; KEY_LEN]) -> Result<Aes256Gcm, String> {
    Aes256Gcm::new_from_slice(key)
        .map_err(|_| "Unable to initialize the Linux profile cipher".to_owned())
}

fn decrypt(key: &[u8; KEY_LEN], nonce: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    let nonce =
        AesNonce::try_from(nonce).map_err(|_| "Unable to decrypt the Linux profile".to_owned())?;
    cipher(key)?
        .decrypt(
            &nonce,
            AesPayload {
                msg: ciphertext,
                aad: AAD,
            },
        )
        .map_err(|_| "Unable to decrypt the Linux profile".to_owned())
}

#[cfg(test)]
mod tests {
    use super::unprotect;

    #[test]
    fn rejects_noncurrent_profile_envelopes() {
        assert_eq!(
            unprotect(&[2]),
            Err("Unsupported Linux profile version 2".to_owned())
        );
    }
}
