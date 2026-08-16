use crate::profile::ProfileHandle;

use super::LocalProfile;
use parking_lot::{Mutex, RwLock};
use std::sync::Arc;
use zeroize::Zeroizing;

#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs,
    path::{Path, PathBuf},
};

pub type ProfileStoreHandle = Arc<ProfileStore>;

#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WasmProfileStorage {
    LocalStorage,
    SessionStorage,
}

#[cfg(target_arch = "wasm32")]
impl Default for WasmProfileStorage {
    fn default() -> Self {
        Self::LocalStorage
    }
}

pub struct ProfileStore {
    backend: ProfileStoreBackend,
    profile: ProfileHandle,
    sequence: Mutex<SequenceState>,
}

const SEQUENCE_BLOCK_SIZE: u64 = 1024;

struct SequenceState {
    next: u64,
    reserved_until: u64,
}

impl Drop for ProfileStore {
    fn drop(&mut self) {
        crate::envelope::clear_group_key_cache();
    }
}

enum ProfileStoreBackend {
    #[cfg(not(target_arch = "wasm32"))]
    Native {
        protected_path: PathBuf,
        writable: bool,
    },

    #[cfg(target_arch = "wasm32")]
    Web {
        key: String,
        storage: WasmProfileStorage,
    },
}

impl ProfileStore {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(dir: impl AsRef<Path>) -> Self {
        let protected_path = dir.as_ref().join("profile.enc");
        let (mut profile, writable) = if let Ok(protected) = fs::read(&protected_path) {
            match crate::platform::secure_storage::unprotect(&protected).and_then(|plaintext| {
                let plaintext = Zeroizing::new(plaintext);
                serde_json::from_slice::<LocalProfile>(&plaintext)
                    .map_err(|error| format!("Protected profile is invalid: {error}"))
            }) {
                Ok(profile) => (profile, true),
                Err(error) => {
                    log::error!(
                        "Unable to unlock protected profile {}; refusing to overwrite it: {}",
                        protected_path.display(),
                        error
                    );
                    (LocalProfile::default(), false)
                }
            }
        } else {
            (LocalProfile::default(), true)
        };
        if profile.identity.normalize_uid() {
            log::warn!("Repaired profile UID to match its signing public key");
        }
        profile.groups.migrate(&profile.identity);
        profile.groups.ensure_dev_group(&profile.identity);
        let sequence = reserve_sequence_block(&mut profile);

        let store = Self {
            backend: ProfileStoreBackend::Native {
                protected_path,
                writable,
            },
            profile: Arc::new(RwLock::new(profile)),
            sequence: Mutex::new(sequence),
        };

        store.save();

        store
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load_wasm(key: impl Into<String>, storage: WasmProfileStorage) -> Self {
        let key = key.into();

        let mut profile = read_wasm_profile(&key, storage).unwrap_or_default();
        if profile.identity.normalize_uid() {
            log::warn!("Repaired profile UID to match its signing public key");
        }
        profile.groups.migrate(&profile.identity);
        profile.groups.ensure_dev_group(&profile.identity);
        let sequence = reserve_sequence_block(&mut profile);

        let store = Self {
            backend: ProfileStoreBackend::Web { key, storage },
            profile: Arc::new(RwLock::new(profile)),
            sequence: Mutex::new(sequence),
        };

        store.save();

        store
    }

    pub fn profile(&self) -> ProfileHandle {
        self.profile.clone()
    }

    pub fn data_dir(&self) -> Option<std::path::PathBuf> {
        match &self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            ProfileStoreBackend::Native { protected_path, .. } => {
                protected_path.parent().map(Path::to_path_buf)
            }
            #[cfg(target_arch = "wasm32")]
            ProfileStoreBackend::Web { .. } => None,
        }
    }

    pub fn next_sequence(&self) -> u64 {
        let mut state = self.sequence.lock();
        if state.next >= state.reserved_until {
            state.reserved_until = state
                .reserved_until
                .checked_add(SEQUENCE_BLOCK_SIZE)
                .expect("Felrax sender sequence exhausted");
            self.profile.write().identity.sequence_reservation = state.reserved_until;
            self.save();
        }
        let sequence = state.next;
        state.next += 1;
        sequence
    }

    pub fn edit<R>(&self, f: impl FnOnce(&mut LocalProfile) -> R) -> R {
        let result = {
            let mut profile = self.profile.write();
            f(&mut profile)
        };

        self.save();

        result
    }

    pub fn save(&self) {
        let profile = self.profile.read();

        let Ok(json) = serde_json::to_string_pretty(&*profile).map(Zeroizing::new) else {
            return;
        };

        match &self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            ProfileStoreBackend::Native {
                protected_path,
                writable,
            } => {
                if !writable {
                    return;
                }
                if let Some(parent) = protected_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                match crate::platform::secure_storage::protect(json.as_bytes()) {
                    Ok(protected) => {
                        if let Err(error) = fs::write(protected_path, protected) {
                            log::error!(
                                "Unable to save protected profile {}: {}",
                                protected_path.display(),
                                error
                            );
                            return;
                        }
                    }
                    Err(error) => log::error!(
                        "Unable to protect profile; plaintext persistence is disabled: {}",
                        error
                    ),
                }
            }

            #[cfg(target_arch = "wasm32")]
            ProfileStoreBackend::Web { key, storage } => {
                if let Some(storage) = wasm_storage(*storage) {
                    let _ = storage.set_item(key, &json);
                }
            }
        }
    }
}

fn reserve_sequence_block(profile: &mut LocalProfile) -> SequenceState {
    let next = profile.identity.sequence_reservation.max(1);
    let reserved_until = next
        .checked_add(SEQUENCE_BLOCK_SIZE)
        .expect("Felrax sender sequence exhausted");
    profile.identity.sequence_reservation = reserved_until;
    SequenceState {
        next,
        reserved_until,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_profile_store(dir: impl AsRef<Path>) -> ProfileStoreHandle {
    Arc::new(ProfileStore::load(dir))
}

#[cfg(target_arch = "wasm32")]
pub fn load_profile_store_wasm(
    key: impl Into<String>,
    storage: WasmProfileStorage,
) -> ProfileStoreHandle {
    Arc::new(ProfileStore::load_wasm(key, storage))
}

#[cfg(target_arch = "wasm32")]
fn read_wasm_profile(key: &str, storage: WasmProfileStorage) -> Option<LocalProfile> {
    let storage = wasm_storage(storage)?;
    let json = storage.get_item(key).ok().flatten()?;

    serde_json::from_str::<LocalProfile>(&json).ok()
}

#[cfg(target_arch = "wasm32")]
fn wasm_storage(kind: WasmProfileStorage) -> Option<web_sys::Storage> {
    let window = web_sys::window()?;

    match kind {
        WasmProfileStorage::LocalStorage => window.local_storage().ok().flatten(),
        WasmProfileStorage::SessionStorage => window.session_storage().ok().flatten(),
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn profile_round_trips_through_dpapi_storage() {
        let directory = std::env::temp_dir().join(format!("felrax-profile-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();

        let store = ProfileStore::load(&directory);
        let original_uid = store.profile().read().identity.uid.clone();
        let first_sequence = store.next_sequence();
        store.edit(|profile| {
            profile.groups.add("Alpha", &profile.identity);
        });
        let protected = fs::read(directory.join("profile.enc")).unwrap();
        assert!(!String::from_utf8_lossy(&protected).contains("correct horse battery staple"));
        assert_eq!(store.profile().read().identity.uid, original_uid);
        drop(store);

        let reloaded = ProfileStore::load(&directory);
        let sequence_after_restart = reloaded.next_sequence();
        assert!(sequence_after_restart >= first_sequence + SEQUENCE_BLOCK_SIZE);
        assert!(
            reloaded
                .profile()
                .read()
                .groups
                .entries
                .contains_key("Alpha")
        );

        fs::remove_dir_all(directory).unwrap();
    }
}
