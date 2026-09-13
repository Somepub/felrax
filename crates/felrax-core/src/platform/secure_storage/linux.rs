use aes_gcm::{
    Aes256Gcm, Nonce as AesNonce,
    aead::{Aead as AesAead, KeyInit as AesKeyInit, Payload as AesPayload},
};
use rand::RngCore;
use std::{fs, io::Write, path::PathBuf};
use zeroize::Zeroizing;

const SERVICE: &str = "felrax";
const ACCOUNT: &str = "profile-protection-key-v1";
const AAD: &[u8] = b"felrax.profile";
const VERSION: u8 = 2;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const HEADER_LEN: usize = 1 + NONCE_LEN;

pub(super) fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let key = load_or_create_key()?;
    let cipher = cipher(&key)?;
    let mut nonce = [0_u8; NONCE_LEN];
    rand::rng().fill_bytes(&mut nonce);
    let ciphertext = cipher
        .encrypt(
            AesNonce::from_slice(&nonce),
            AesPayload {
                msg: plaintext,
                aad: AAD,
            },
        )
        .map_err(|_| "Unable to encrypt the Linux profile".to_owned())?;
    let mut output = Vec::with_capacity(HEADER_LEN + ciphertext.len());

    output.push(VERSION);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&ciphertext);
    Ok(output)
}

pub(super) fn unprotect(protected: &[u8]) -> Result<Vec<u8>, String> {
    let (version, nonce, ciphertext) = parse(protected)?;
    let key = load_key()?;

    if version != VERSION {
        return Err(format!("Unsupported Linux profile version {version}"));
    }

    cipher(&key)?
        .decrypt(
            AesNonce::from_slice(nonce),
            AesPayload {
                msg: ciphertext,
                aad: AAD,
            },
        )
        .map_err(|_| "Unable to decrypt the Linux profile".to_owned())
}

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, ACCOUNT)
        .map_err(|error| format!("Unable to open the Linux keyring: {error}"))
}

fn load_key() -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    match keyring_load_key() {
        Ok(key) => Ok(key),
        Err(keyring_error) => match file_load_key() {
            Ok(key) => Ok(key),
            Err(file_error) => Err(format!(
                "Unable to read the Linux profile key from the keyring ({keyring_error}) or from the fallback key file ({file_error})"
            )),
        },
    }
}

fn load_or_create_key() -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    match keyring_load_or_create_key() {
        Ok(key) => Ok(key),
        Err(keyring_error) => {
            log::warn!(
                "Linux keyring is unavailable ({keyring_error}); falling back to a local key file for profile protection"
            );
            file_load_or_create_key()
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
            rand::rng().fill_bytes(key.as_mut());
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
    if let Ok(secret) = fs::read(&path) {
        return parse_key(&Zeroizing::new(secret));
    }

    let mut key = Zeroizing::new([0_u8; KEY_LEN]);
    rand::rng().fill_bytes(key.as_mut());

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Unable to create {}: {error}", parent.display()))?;
    }

    write_key_file(&path, key.as_ref())?;

    Ok(key)
}

#[cfg(unix)]
fn write_key_file(path: &PathBuf, key: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| format!("Unable to create {}: {error}", path.display()))?;
    file.write_all(key)
        .map_err(|error| format!("Unable to write {}: {error}", path.display()))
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

fn parse(protected: &[u8]) -> Result<(u8, &[u8], &[u8]), String> {
    if protected.len() < HEADER_LEN + TAG_LEN {
        return Err("Protected Linux profile is truncated".to_owned());
    }
    if protected[0] != VERSION {
        return Err(format!(
            "Unsupported Linux profile version {}",
            protected[0]
        ));
    }

    Ok((
        protected[0],
        &protected[1..HEADER_LEN],
        &protected[HEADER_LEN..],
    ))
}
