//! Flathub storage uses an application secret scoped by the desktop portal.

use super::{KEY_LEN, unprotect};
use hkdf::Hkdf;
use sha2::Sha256;
use std::{fs, io::ErrorKind, path::Path, sync::OnceLock};
use zeroize::Zeroizing;

type Key = Zeroizing<[u8; KEY_LEN]>;

pub(super) fn enabled() -> bool {
    Path::new("/.flatpak-info").exists()
}

fn derive(secret: &[u8]) -> Result<Key, String> {
    if secret.is_empty() {
        return Err("The Secret portal returned an empty secret".into());
    }
    let mut key = Zeroizing::new([0; KEY_LEN]);
    Hkdf::<Sha256>::new(None, secret)
        .expand(b"app.felrax.Felrax/profile-protection/v1", key.as_mut())
        .map_err(|_| "Unable to derive the Flatpak profile key".to_owned())?;
    Ok(key)
}

pub(super) fn key() -> Result<Key, String> {
    static KEY: OnceLock<Key> = OnceLock::new();
    if let Some(key) = KEY.get() {
        return Ok(key.clone());
    }
    let secret = Zeroizing::new(
        futures_lite::future::block_on(ashpd::desktop::secret::retrieve())
            .map_err(|e| format!("Unable to retrieve the Flatpak application secret: {e}"))?,
    );
    let key = derive(&secret)?;
    Ok(KEY.get_or_init(|| key).clone())
}

pub fn prepare_profile(dir: &Path) -> Result<(), String> {
    if !enabled() {
        return Ok(());
    }
    key()?;
    let mut failure = None;
    for name in ["profile.enc", "profile.enc.bak"] {
        let path = dir.join(name);
        match fs::read(&path) {
            Ok(bytes) => match unprotect(&bytes).map(Zeroizing::new) {
                Ok(_) => return Ok(()),
                Err(e) => {
                    failure.get_or_insert_with(|| format!("Cannot unlock {}: {e}", path.display()));
                }
            },
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("Unable to read {}: {e}", path.display())),
        }
    }
    failure.map_or(Ok(()), Err)
}
