use super::{LocalProfile, ProfileHandle};
use parking_lot::RwLock;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct ProfileStorage {
    path: PathBuf,
}

impl ProfileStorage {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self {
            path: dir.as_ref().join("profile.json"),
        }
    }

    pub fn load(&self) -> LocalProfile {
        if let Ok(data) = fs::read_to_string(&self.path) {
            if let Ok(profile) = serde_json::from_str::<LocalProfile>(&data) {
                return profile;
            }
        }

        let profile = LocalProfile::default();

        self.save(&profile);

        profile
    }

    pub fn save(&self, profile: &LocalProfile) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let _ = fs::write(&self.path, serde_json::to_string_pretty(profile).unwrap());
    }
}

pub fn load_profile(dir: impl AsRef<Path>) -> ProfileHandle {
    let storage = ProfileStorage::new(dir);

    Arc::new(RwLock::new(storage.load()))
}

pub fn save_profile(dir: impl AsRef<Path>, profile: &ProfileHandle) {
    let storage = ProfileStorage::new(dir);

    storage.save(&profile.read());
}
