use super::{
    LocalProfile, PROFILE_FORMAT_VERSION, PROFILE_SCHEMA_VERSION,
    settings::default_location_api_url,
};
use crate::plugin::PluginCommand;
use crate::profile::ProfileHandle;
use parking_lot::{Mutex, RwLock};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::platform::secure_storage::{protect, unprotect};

#[cfg(not(target_arch = "wasm32"))]
use zeroize::Zeroizing;

pub type ProfileStoreHandle = Arc<ProfileStore>;

#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WasmProfileStorage {
    Memory,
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
    save_lock: Mutex<()>,
    hosted_command_tx: Mutex<Option<crossbeam_channel::Sender<PluginCommand>>>,
    hosted_ready: AtomicBool,
}

const SEQUENCE_BLOCK_SIZE: u64 = 1024;

struct SequenceState {
    next: u64,
    reserved_until: u64,
}

impl Drop for ProfileStore {
    fn drop(&mut self) {}
}

enum ProfileStoreBackend {
    #[cfg(not(target_arch = "wasm32"))]
    Native {
        protected_path: PathBuf,
        writable: bool,
    },

    #[cfg(target_arch = "wasm32")]
    Web { key: String },

    #[cfg(target_arch = "wasm32")]
    Memory,
}

impl ProfileStore {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(dir: impl AsRef<Path>) -> Self {
        let protected_path = dir.as_ref().join("profile.enc");
        let backup_path = protected_path.with_extension("enc.bak");
        log::debug!("ProfileStore::load: reading {}", protected_path.display());
        let (mut profile, writable) = match load_profile_file(&protected_path) {
            Ok(profile) => (profile, true),
            Err(primary_error) => match load_profile_file(&backup_path) {
                Ok(profile) => {
                    log::warn!(
                        "Primary profile unavailable ({}); recovering validated backup {}",
                        primary_error,
                        backup_path.display()
                    );
                    if protected_path.exists() {
                        recover_damaged_profile(&protected_path);
                    }
                    if let Err(error) = fs::copy(&backup_path, &protected_path) {
                        log::error!(
                            "Unable to restore profile backup {}: {error}",
                            protected_path.display()
                        );
                    }
                    (profile, true)
                }
                Err(backup_error) => {
                    log::error!(
                        "Unable to load profile or backup (primary: {primary_error}; backup: {backup_error}); starting fresh"
                    );
                    if protected_path.exists() {
                        recover_damaged_profile(&protected_path);
                    }
                    (LocalProfile::default(), true)
                }
            },
        };
        log::debug!(
            "Loaded profile callsign={:?} uid={}",
            profile.identity.callsign,
            profile.identity.uid.chars().take(8).collect::<String>(),
        );
        migrate_profile(&mut profile);
        if profile.identity.normalize_uid() {
            log::warn!("Repaired profile UID to match its signing public key");
        }
        let sequence = reserve_sequence_block(&mut profile);

        let store = Self {
            backend: ProfileStoreBackend::Native {
                protected_path,
                writable,
            },
            profile: Arc::new(RwLock::new(profile)),
            sequence: Mutex::new(sequence),
            save_lock: Mutex::new(()),
            hosted_command_tx: Mutex::new(None),
            hosted_ready: AtomicBool::new(false),
        };

        store.save();

        store
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn load_wasm(key: impl Into<String>, storage: WasmProfileStorage) -> Self {
        let key = key.into();

        let stored = if storage == WasmProfileStorage::Memory {
            None
        } else {
            match crate::platform::web_store::load(&key).await {
                Some(bytes) => match serde_json::from_slice::<LocalProfile>(&bytes) {
                    Ok(profile) => {
                        log::info!("loaded profile from IndexedDB ({} bytes)", bytes.len());
                        Some(profile)
                    }
                    Err(error) => {
                        log::error!("stored profile is invalid; refusing to use it: {error}");
                        None
                    }
                },
                None => None,
            }
        };

        let stored = stored.or_else(|| {
            read_wasm_profile(&key, storage).inspect(|_| {
                log::info!("migrating profile out of web storage into IndexedDB");
            })
        });

        let mut profile = stored.unwrap_or_else(|| {
            if storage == WasmProfileStorage::Memory {
                log::debug!("starting an ephemeral hosted profile pending the native snapshot");
            } else {
                log::warn!("no stored profile under {key:?}; starting from a fresh identity");
            }
            LocalProfile::default()
        });
        migrate_profile(&mut profile);
        if profile.identity.normalize_uid() {
            log::warn!("Repaired profile UID to match its signing public key");
        }
        let sequence = reserve_sequence_block(&mut profile);

        let backend = if storage == WasmProfileStorage::Memory {
            ProfileStoreBackend::Memory
        } else {
            ProfileStoreBackend::Web { key }
        };
        let store = Self {
            backend,
            profile: Arc::new(RwLock::new(profile)),
            sequence: Mutex::new(sequence),
            save_lock: Mutex::new(()),
            hosted_command_tx: Mutex::new(None),
            hosted_ready: AtomicBool::new(false),
        };

        store.save();

        store
    }

    pub fn profile(&self) -> ProfileHandle {
        self.profile.clone()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_persistent(&self) -> bool {
        true
    }

    #[cfg(target_arch = "wasm32")]
    pub fn is_persistent(&self) -> bool {
        !matches!(self.backend, ProfileStoreBackend::Memory)
    }

    pub fn data_dir(&self) -> Option<std::path::PathBuf> {
        match &self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            ProfileStoreBackend::Native { protected_path, .. } => {
                protected_path.parent().map(Path::to_path_buf)
            }
            #[cfg(target_arch = "wasm32")]
            ProfileStoreBackend::Web { .. } => None,
            #[cfg(target_arch = "wasm32")]
            ProfileStoreBackend::Memory => None,
        }
    }

    /// Returns a user-facing recovery notice when a damaged profile was preserved.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn recovery_notice(&self) -> Option<String> {
        let directory = self.data_dir()?;
        let found = std::fs::read_dir(&directory).ok()?.flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("profile.recovery.")
        });
        found.then(|| {
            "A damaged profile was preserved as a recovery copy. Review it before deleting it."
                .to_owned()
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub fn recovery_notice(&self) -> Option<String> {
        None
    }

    pub fn next_sequence(&self) -> u64 {
        let mut state = self.sequence.lock();
        if state.next >= state.reserved_until {
            let Some(reserved_until) = state.reserved_until.checked_add(SEQUENCE_BLOCK_SIZE) else {
                log::error!("Felrax sender sequence exhausted");
                return u64::MAX;
            };
            state.reserved_until = reserved_until;
            self.profile.write().identity.sequence_reservation = state.reserved_until;
            self.save();
        }
        let sequence = state.next;
        state.next += 1;
        sequence
    }

    pub fn set_hosted_command_forwarder(&self, sender: crossbeam_channel::Sender<PluginCommand>) {
        *self.hosted_command_tx.lock() = Some(sender);
    }

    pub fn mark_hosted_ready(&self) {
        self.hosted_ready.store(true, Ordering::Release);
    }

    pub fn is_hosted_view(&self) -> bool {
        self.hosted_command_tx.lock().is_some()
    }

    pub fn forward_hosted_command(&self, command: PluginCommand) -> bool {
        self.hosted_command_tx
            .lock()
            .as_ref()
            .is_some_and(|sender| sender.send(command).is_ok())
    }

    pub fn edit<R>(&self, f: impl FnOnce(&mut LocalProfile) -> R) -> R {
        let result = self.edit_without_save(f);
        self.save();
        result
    }

    pub fn edit_without_save<R>(&self, f: impl FnOnce(&mut LocalProfile) -> R) -> R {
        let hosted_command_tx = self
            .hosted_ready
            .load(Ordering::Acquire)
            .then(|| self.hosted_command_tx.lock().clone())
            .flatten();
        let (result, profile_update) = {
            let mut profile = self.profile.write();
            let previous_callsign = profile.identity.callsign.clone();
            let identity_device_id = profile.identity.device_id().to_owned();
            let before = hosted_command_tx.as_ref().map(|_| {
                (
                    profile.identity.callsign.clone(),
                    profile.settings.clone(),
                    profile.map_camera,
                )
            });
            let result = f(&mut profile);
            if previous_callsign != profile.identity.callsign {
                let callsign = profile.identity.callsign.clone();
                for group in profile.groups.entries.values_mut() {
                    if let Some(member) = group.members.get_mut(&identity_device_id) {
                        member.display_name.clone_from(&callsign);
                    }
                }
            }
            let profile_update = before.and_then(|before| {
                let after = (
                    profile.identity.callsign.clone(),
                    profile.settings.clone(),
                    profile.map_camera,
                );
                (before != after).then_some(after)
            });
            (result, profile_update)
        };

        if let (Some(sender), Some((callsign, settings, map_camera))) =
            (hosted_command_tx, profile_update)
        {
            let _ = sender.send(PluginCommand::UpdateUiProfile {
                callsign,
                settings,
                map_camera,
            });
        }
        result
    }

    pub fn save(&self) {
        let _save_guard = self.save_lock.lock();
        let (json, group_count, epoch_count) = {
            let profile = self.profile.read();
            let Ok(json) = serde_json::to_string(&*profile) else {
                return;
            };
            (
                json,
                profile.identity.mls_storage_group_count(),
                profile.identity.mls_storage_epoch_count(),
            )
        };
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (group_count, epoch_count);
        #[cfg(not(target_arch = "wasm32"))]
        let json = Zeroizing::new(json);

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
                match protect(json.as_bytes()) {
                    Ok(protected) => {
                        if let Err(error) = atomic_write(protected_path, &protected) {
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
            ProfileStoreBackend::Web { key } => {
                log::trace!(
                    "queueing profile write ({} bytes, {} group state(s), {} retained epoch blob(s))",
                    json.len(),
                    group_count,
                    epoch_count
                );
                crate::platform::web_store::queue_save(key, json);
            }

            #[cfg(target_arch = "wasm32")]
            ProfileStoreBackend::Memory => {}
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn load_profile_file(path: &Path) -> Result<LocalProfile, String> {
    let protected = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    log::debug!(
        "ProfileStore::load: found {} bytes at {}",
        protected.len(),
        path.display()
    );
    unprotect(&protected)
        .map_err(|error| format!("unable to decrypt {}: {error}", path.display()))
        .and_then(|plaintext| {
            let plaintext = Zeroizing::new(plaintext);
            serde_json::from_slice::<LocalProfile>(&plaintext)
                .map_err(|error| format!("invalid profile {}: {error}", path.display()))
        })
}

#[cfg(not(target_arch = "wasm32"))]
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    let suffix = std::process::id();
    let temporary = path.with_extension(format!("enc.tmp.{suffix}"));
    let backup = path.with_extension("enc.bak");

    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;

        let had_existing = path.exists();
        if had_existing {
            let _ = fs::remove_file(&backup);
            fs::rename(path, &backup)?;
        }
        if let Err(error) = fs::rename(&temporary, path) {
            if had_existing {
                let _ = fs::rename(&backup, path);
            }
            return Err(error);
        }
        // Retain the previous generation as a recoverable backup.
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(not(target_arch = "wasm32"))]
fn recover_damaged_profile(path: &Path) {
    if !path.exists() {
        return;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    let recovery = path.with_extension(format!("recovery.{stamp}"));
    match fs::rename(path, &recovery) {
        Ok(()) => log::warn!(
            "Moved damaged profile to {} and created fresh state",
            recovery.display()
        ),
        Err(error) => log::error!(
            "Unable to preserve damaged profile {}: {error}",
            path.display()
        ),
    }
}

fn migrate_profile(profile: &mut LocalProfile) {
    profile.settings.ensure_public_felrax_server();
    let location_api_url = profile.settings.linux_location_api_url.trim();
    if location_api_url.is_empty()
        || (!location_api_url.starts_with("http://") && !location_api_url.starts_with("https://"))
    {
        profile.settings.linux_location_api_url = default_location_api_url();
    }
    if profile.settings.radio_gnss_port == 0 {
        profile.settings.radio_gnss_port = 4349;
    }
    if profile.format_version == 0 {
        profile.format_version = PROFILE_FORMAT_VERSION;
    }
    if profile.schema_version == 0 {
        profile.schema_version = PROFILE_SCHEMA_VERSION;
    }
    if profile.format_version != PROFILE_FORMAT_VERSION
        || profile.schema_version != PROFILE_SCHEMA_VERSION
    {
        log::warn!(
            "Migrating profile format/schema {} / {} to {} / {}",
            profile.format_version,
            profile.schema_version,
            PROFILE_FORMAT_VERSION,
            PROFILE_SCHEMA_VERSION
        );
        profile.format_version = PROFILE_FORMAT_VERSION;
        profile.schema_version = PROFILE_SCHEMA_VERSION;
    }
}

fn reserve_sequence_block(profile: &mut LocalProfile) -> SequenceState {
    let next = profile.identity.sequence_reservation.max(1);
    let reserved_until = next.saturating_add(SEQUENCE_BLOCK_SIZE);
    if reserved_until == u64::MAX {
        log::error!("Felrax sender sequence exhausted");
    }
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
pub async fn load_profile_store_wasm(
    key: impl Into<String>,
    storage: WasmProfileStorage,
) -> ProfileStoreHandle {
    Arc::new(ProfileStore::load_wasm(key, storage).await)
}

#[cfg(target_arch = "wasm32")]
fn read_wasm_profile(key: &str, storage: WasmProfileStorage) -> Option<LocalProfile> {
    if storage == WasmProfileStorage::Memory {
        return None;
    }
    let storage = wasm_storage(storage)?;
    let json = storage.get_item(key).ok().flatten()?;

    serde_json::from_str::<LocalProfile>(&json).ok()
}

#[cfg(target_arch = "wasm32")]
fn wasm_storage(kind: WasmProfileStorage) -> Option<web_sys::Storage> {
    let window = web_sys::window()?;

    match kind {
        WasmProfileStorage::Memory => None,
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
            profile.groups.add("Alpha", &mut profile.identity).unwrap();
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
