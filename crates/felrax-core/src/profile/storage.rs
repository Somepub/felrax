use crate::profile::ProfileHandle;

use super::LocalProfile;
use parking_lot::RwLock;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
pub type ProfileStoreHandle = Arc<ProfileStore>;

pub struct ProfileStore {
    path: PathBuf,
    profile: ProfileHandle,
}

impl ProfileStore {
    pub fn load(dir: impl AsRef<Path>) -> Self {
        let path = dir.as_ref().join("profile.json");

        let profile = if let Ok(data) = fs::read_to_string(&path) {
            serde_json::from_str::<LocalProfile>(&data).unwrap_or_default()
        } else {
            LocalProfile::default()
        };

        let store = Self {
            path,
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
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let profile = self.profile.read();

        if let Ok(json) = serde_json::to_string_pretty(&*profile) {
            let _ = fs::write(&self.path, json);
        }
    }
}

pub fn load_profile_store(dir: impl AsRef<Path>) -> ProfileStoreHandle {
    Arc::new(ProfileStore::load(dir))
}
