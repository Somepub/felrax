//! Protected profile persistence, backup recovery, and sender sequence reservations.
//!
//! Native loads recover from a validated backup; if both files are unreadable,
//! the bad backup is archived and a fresh profile is saved. Sequence blocks reduce
//! writes while skipping reserved values after restart.

use super::{LocalProfile, PROFILE_FORMAT_VERSION, PROFILE_SCHEMA_VERSION};
#[cfg(target_arch = "wasm32")]
use crate::platform;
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
thread_local! {
    static BROWSER_PROFILE_SAVED: std::cell::Cell<Option<fn()>> = const { std::cell::Cell::new(None) };
}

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
    Web { key: String, writable: bool },

    #[cfg(target_arch = "wasm32")]
    Memory,
}

impl ProfileStore {
    #[cfg(target_arch = "wasm32")]
    pub fn set_browser_save_hook(&self, hook: Option<fn()>) {
        BROWSER_PROFILE_SAVED.with(|slot| slot.set(hook));
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(dir: impl AsRef<Path>) -> Self {
        let protected_path = dir.as_ref().join("profile.enc");
        let backup_path = protected_path.with_extension("enc.bak");
        let existing_data = protected_path.exists() || backup_path.exists();
        log::debug!("ProfileStore::load: reading {}", protected_path.display());
        let (mut profile, writable) = match load_profile_file(&protected_path) {
            Ok(profile) => (profile, true),
            Err(primary_error) if is_unsupported_profile_version(&primary_error) => {
                let writable = if existing_data {
                    match archive_unreadable_profile_files(&protected_path, &backup_path) {
                        Ok(archived_paths) => {
                            log::warn!(
                                "Unsupported profile version ({}); archived old profile files to [{}] and starting a fresh profile",
                                primary_error,
                                archived_paths
                                    .iter()
                                    .map(|path| path.display().to_string())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            );
                            true
                        }
                        Err(error) => {
                            log::error!(
                                "Unsupported profile version ({}); could not archive old profile files: {error}; disabling persistence",
                                primary_error
                            );
                            false
                        }
                    }
                } else {
                    true
                };
                (LocalProfile::default(), writable)
            }
            Err(primary_error) => match load_profile_file(&backup_path) {
                Ok(profile) => {
                    log::warn!(
                        "Primary profile unavailable ({}); recovering validated backup {}",
                        primary_error,
                        backup_path.display()
                    );
                    if let Err(error) = fs::copy(&backup_path, &protected_path) {
                        log::error!(
                            "Unable to restore profile backup {}: {error}",
                            protected_path.display()
                        );
                    }
                    (profile, true)
                }
                Err(backup_error) => {
                    let writable = if existing_data {
                        match archive_unreadable_profile_files(&protected_path, &backup_path) {
                            Ok(archived_paths) => {
                                log::warn!(
                                    "Unable to load existing profile or backup (primary: {primary_error}; backup: {backup_error}); archived unreadable files to [{}] and starting a fresh profile",
                                    archived_paths
                                        .iter()
                                        .map(|path| path.display().to_string())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                );
                                true
                            }
                            Err(error) => {
                                log::error!(
                                    "Unable to load existing profile or backup (primary: {primary_error}; backup: {backup_error}); could not archive unreadable profile files: {error}; disabling persistence"
                                );
                                false
                            }
                        }
                    } else {
                        log::info!("No existing profile found; creating a new profile");
                        true
                    };
                    (LocalProfile::default(), writable)
                }
            },
        };
        log::debug!(
            "Loaded profile callsign={:?} uid={}",
            profile.identity.callsign,
            profile.identity.uid.chars().take(8).collect::<String>(),
        );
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

        if writable {
            store.save();
        }

        store
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn load_wasm(
        key: impl Into<String>,
        storage: WasmProfileStorage,
    ) -> Result<Self, String> {
        let key = key.into();
        let stored = if storage == WasmProfileStorage::Memory {
            None
        } else if let Some(bytes) = platform::web_store::load_checked(&key).await? {
            match decode_profile(&bytes) {
                Ok(profile) => Some(profile),
                Err(error) => {
                    let backup_key = format!("{key}.bak");
                    platform::web_store::save_checked(&backup_key, bytes).await?;
                    log::warn!(
                        "Browser profile is unusable ({error}); preserved it as {backup_key:?} and starting a fresh profile"
                    );
                    None
                }
            }
        } else {
            None
        };

        let mut profile = stored.unwrap_or_else(|| {
            if storage == WasmProfileStorage::Memory {
                log::debug!("starting an ephemeral hosted profile pending the native snapshot");
            } else {
                log::warn!("no stored profile under {key:?}; starting from a fresh identity");
            }
            LocalProfile::default()
        });
        if profile.identity.normalize_uid() {
            log::warn!("Repaired profile UID to match its signing public key");
        }
        log::debug!(
            "Loaded browser profile callsign={:?} uid={}",
            profile.identity.callsign,
            profile.identity.uid.chars().take(8).collect::<String>(),
        );
        let sequence = reserve_sequence_block(&mut profile);

        let backend = if storage == WasmProfileStorage::Memory {
            ProfileStoreBackend::Memory
        } else {
            ProfileStoreBackend::Web {
                key,
                writable: true,
            }
        };
        let store = Self {
            backend,
            profile: Arc::new(RwLock::new(profile)),
            sequence: Mutex::new(sequence),
            save_lock: Mutex::new(()),
            hosted_command_tx: Mutex::new(None),
            hosted_ready: AtomicBool::new(false),
        };

        if let ProfileStoreBackend::Web { key, .. } = &store.backend {
            let payload = serde_json::to_vec(&*store.profile.read())
                .map_err(|error| format!("unable to encode browser profile: {error}"))?;
            platform::web_store::save_checked(key, payload).await?;
        }

        Ok(store)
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

    /// Allocate a sender sequence, reserving another persisted block when needed.
    ///
    /// Persistence is attempted before consuming a new block. Since `save` logs
    /// errors rather than returning them, failed storage weakens restart durability.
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
                settings: Box::new(settings),
                map_camera,
            });
        }
        result
    }

    pub fn save(&self) {
        #[cfg(target_arch = "wasm32")]
        BROWSER_PROFILE_SAVED.with(|slot| {
            if let Some(hook) = slot.get() {
                hook();
            }
        });
        let _save_guard = self.save_lock.lock();
        let json = {
            let profile = self.profile.read();
            let Ok(json) = serde_json::to_string(&*profile) else {
                return;
            };
            json
        };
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
                        }
                    }
                    Err(error) => log::error!(
                        "Unable to protect profile; plaintext persistence is disabled: {}",
                        error
                    ),
                }
            }

            #[cfg(target_arch = "wasm32")]
            ProfileStoreBackend::Web { key, writable } => {
                if !writable {
                    return;
                }
                log::trace!("queueing profile write ({} bytes)", json.len());
                platform::web_store::queue_save(key, json);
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
    let plaintext = unprotect(&protected)
        .map_err(|error| format!("unable to decrypt {}: {error}", path.display()))?;
    let plaintext = Zeroizing::new(plaintext);
    decode_profile(&plaintext)
        .map_err(|error| format!("invalid profile {}: {error}", path.display()))
}

fn decode_profile(bytes: &[u8]) -> Result<LocalProfile, String> {
    let value = serde_json::from_slice::<serde_json::Value>(bytes)
        .map_err(|error| format!("profile data is invalid: {error}"))?;
    let format_version = value
        .get("format_version")
        .and_then(serde_json::Value::as_u64);
    let schema_version = value
        .get("schema_version")
        .and_then(serde_json::Value::as_u64);
    if format_version != Some(u64::from(PROFILE_FORMAT_VERSION))
        || schema_version != Some(u64::from(PROFILE_SCHEMA_VERSION))
    {
        return Err(format!(
            "Unsupported profile version format={format_version:?} schema={schema_version:?} (expected format={PROFILE_FORMAT_VERSION} schema={PROFILE_SCHEMA_VERSION})"
        ));
    }
    serde_json::from_slice::<LocalProfile>(bytes)
        .map_err(|error| format!("profile data is invalid: {error}"))
}

#[cfg(not(target_arch = "wasm32"))]
fn is_unsupported_profile_version(error: &str) -> bool {
    error.starts_with("Unsupported Linux profile version ")
        || error.contains("Unsupported profile version ")
}

#[cfg(not(target_arch = "wasm32"))]
fn archive_unreadable_profile_files(
    protected_path: &Path,
    backup_path: &Path,
) -> Result<Vec<PathBuf>, std::io::Error> {
    let mut archived = Vec::new();
    for path in [protected_path, backup_path] {
        let archive_path = match archive_unreadable_profile_file(path)? {
            Some(archive_path) => archive_path,
            None => continue,
        };
        archived.push(archive_path);
    }
    Ok(archived)
}

#[cfg(not(target_arch = "wasm32"))]
fn archive_unreadable_profile_file(path: &Path) -> Result<Option<PathBuf>, std::io::Error> {
    match fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }

    let mut archive_path = path.with_extension("unreadable");
    let mut suffix = 2_u32;
    while fs::symlink_metadata(&archive_path).is_ok() {
        archive_path = path.with_extension(format!("unreadable.{suffix}"));
        suffix = suffix.checked_add(1).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "no free profile archive suffix remains",
            )
        })?;
    }

    fs::rename(path, &archive_path)?;
    Ok(Some(archive_path))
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
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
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
) -> Result<ProfileStoreHandle, String> {
    Ok(Arc::new(ProfileStore::load_wasm(key, storage).await?))
}

#[cfg(all(test, any(target_os = "linux", target_os = "windows")))]
mod recovery_tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn unreadable_existing_profile_is_archived_and_replaced_with_fresh_profile() {
        let directory =
            std::env::temp_dir().join(format!("felrax-profile-recovery-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("profile.enc");
        let original = b"damaged profile data";
        fs::write(&path, original).unwrap();

        let store = ProfileStore::load(&directory);
        store.edit(|profile| profile.identity.callsign = "temporary recovery".to_owned());
        drop(store);

        assert!(load_profile_file(&path).is_ok());
        assert_eq!(
            fs::read(directory.join("profile.unreadable")).unwrap(),
            original
        );
        assert_eq!(
            ProfileStore::load(&directory)
                .profile()
                .read()
                .identity
                .callsign,
            "temporary recovery"
        );
        fs::remove_dir_all(directory).unwrap();
    }
}

#[cfg(all(test, target_os = "android"))]
mod android_recovery_tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn unreadable_profile_is_archived() {
        let directory =
            std::env::temp_dir().join(format!("felrax-profile-recovery-{}", Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("profile.enc");
        let original = b"damaged profile data";
        fs::write(&path, original).unwrap();

        let archived =
            archive_unreadable_profile_files(&path, &path.with_extension("enc.bak")).unwrap();

        assert_eq!(archived.len(), 1);
        assert_eq!(fs::read(&archived[0]).unwrap(), original);
        assert!(!path.exists());
        fs::remove_dir_all(directory).unwrap();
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
