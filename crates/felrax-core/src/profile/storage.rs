use crate::profile::ProfileHandle;

use super::LocalProfile;
use parking_lot::RwLock;
use std::sync::Arc;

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
}

enum ProfileStoreBackend {
    #[cfg(not(target_arch = "wasm32"))]
    Native { path: PathBuf },

    #[cfg(target_arch = "wasm32")]
    Web {
        key: String,
        storage: WasmProfileStorage,
    },
}

impl ProfileStore {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(dir: impl AsRef<Path>) -> Self {
        let path = dir.as_ref().join("profile.json");

        let mut profile = if let Ok(data) = fs::read_to_string(&path) {
            serde_json::from_str::<LocalProfile>(&data).unwrap_or_default()
        } else {
            LocalProfile::default()
        };
        profile.groups.remove_insecure_legacy_entries();
        profile.groups.ensure_dev_group();

        let store = Self {
            backend: ProfileStoreBackend::Native { path },
            profile: Arc::new(RwLock::new(profile)),
        };

        store.save();

        store
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load_wasm(key: impl Into<String>, storage: WasmProfileStorage) -> Self {
        let key = key.into();

        let mut profile = read_wasm_profile(&key, storage).unwrap_or_default();
        profile.groups.remove_insecure_legacy_entries();
        profile.groups.ensure_dev_group();

        let store = Self {
            backend: ProfileStoreBackend::Web { key, storage },
            profile: Arc::new(RwLock::new(profile)),
        };

        store.save();

        store
    }

    pub fn profile(&self) -> ProfileHandle {
        self.profile.clone()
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

        let Ok(json) = serde_json::to_string_pretty(&*profile) else {
            return;
        };

        match &self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            ProfileStoreBackend::Native { path } => {
                if let Some(parent) = path.parent() {
                    let _ = fs::create_dir_all(parent);
                }

                let _ = fs::write(path, json);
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
