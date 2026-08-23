use chacha20poly1305::{
    ChaCha20Poly1305, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use rand::RngCore;
use zeroize::Zeroizing;

const SERVICE: &str = "felrax";
const ACCOUNT: &str = "profile-protection-key-v1";
const AAD: &[u8] = b"felrax.profile";
const VERSION: u8 = 1;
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
            Nonce::from_slice(&nonce),
            Payload {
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
    let (nonce, ciphertext) = parse(protected)?;
    let key = load_key()?;

    cipher(&key)?
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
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
    let secret = Zeroizing::new(
        entry()?
            .get_secret()
            .map_err(|error| format!("Unable to read the Linux profile key: {error}"))?,
    );
    parse_key(&secret)
}

fn load_or_create_key() -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let entry = entry()?;

    match entry.get_secret() {
        Ok(secret) => parse_key(&Zeroizing::new(secret)),
        Err(keyring::Error::NoEntry) => {
            let mut key = Zeroizing::new([0_u8; KEY_LEN]);
            rand::rng().fill_bytes(key.as_mut());
            entry
                .set_secret(key.as_ref())
                .map_err(|error| format!("Unable to store the Linux profile key: {error}"))?;
            Ok(key)
        }
        Err(error) => Err(format!("Unable to read the Linux profile key: {error}")),
    }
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

fn cipher(key: &[u8; KEY_LEN]) -> Result<ChaCha20Poly1305, String> {
    ChaCha20Poly1305::new_from_slice(key)
        .map_err(|_| "Unable to initialize the Linux profile cipher".to_owned())
}

fn parse(protected: &[u8]) -> Result<(&[u8], &[u8]), String> {
    if protected.len() < HEADER_LEN + TAG_LEN {
        return Err("Protected Linux profile is truncated".to_owned());
    }
    if protected[0] != VERSION {
        return Err(format!(
            "Unsupported Linux profile version {}",
            protected[0]
        ));
    }

    Ok((&protected[1..HEADER_LEN], &protected[HEADER_LEN..]))
}
