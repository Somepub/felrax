//! Cache handling for GPS providers.

use super::GpsLocation;
#[cfg(target_arch = "wasm32")]
use crate::platform;
use parking_lot::RwLock;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use crate::platform::secure_storage::{protect, unprotect};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

#[cfg(target_arch = "wasm32")]
const WEB_RECORD_ID: &str = "felrax.last-known-location";
#[cfg(not(target_arch = "wasm32"))]
const SAVE_INTERVAL_SECS: u64 = 10;

#[derive(Clone)]
pub struct LastKnownLocationStore {
    location: Arc<RwLock<Option<GpsLocation>>>,
    #[cfg(not(target_arch = "wasm32"))]
    write_tx: Option<crossbeam_channel::Sender<GpsLocation>>,
    #[cfg(not(target_arch = "wasm32"))]
    last_enqueued_at: Arc<AtomicU64>,
    #[cfg(target_arch = "wasm32")]
    persistent: bool,
}

impl LastKnownLocationStore {
    #[cfg(target_arch = "wasm32")]
    pub fn open(_directory: Option<std::path::PathBuf>, persistent: bool) -> Self {
        Self {
            location: Arc::new(RwLock::new(None)),
            persistent,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(directory: Option<PathBuf>, persistent: bool) -> Self {
        let path = directory.map(|directory| directory.join("last-known-location.encfx"));
        let location = path
            .as_ref()
            .filter(|_| persistent)
            .and_then(|path| {
                fs::read(path)
                    .or_else(|_| fs::read(path.with_extension("encfx.bak")))
                    .ok()
            })
            .and_then(|bytes| unprotect(&bytes).ok())
            .and_then(|bytes| serde_json::from_slice::<GpsLocation>(&bytes).ok())
            .and_then(|location| location.sanitized());

        let (write_tx, write_rx) = crossbeam_channel::bounded(1);
        if let Some(path) = path.clone().filter(|_| persistent) {
            std::thread::Builder::new()
                .name("felrax-location-cache".to_owned())
                .spawn(move || {
                    while let Ok(location) = write_rx.recv() {
                        let Ok(bytes) = serde_json::to_vec(&location) else {
                            continue;
                        };
                        let Ok(protected) = protect(&bytes) else {
                            continue;
                        };
                        if let Some(parent) = path.parent() {
                            let _ = fs::create_dir_all(parent);
                        }
                        if let Err(error) = write_location_cache(&path, &protected) {
                            log::warn!(
                                "unable to persist last known location {}: {error}",
                                path.display()
                            );
                        }
                    }
                })
                .ok();
        }

        Self {
            location: Arc::new(RwLock::new(location)),
            write_tx: persistent.then_some(write_tx),
            last_enqueued_at: Arc::new(AtomicU64::new(0)),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn open_wasm(persistent: bool) -> Self {
        let location = if persistent {
            platform::web_store::load(WEB_RECORD_ID)
                .await
                .and_then(|bytes| serde_json::from_slice::<GpsLocation>(&bytes).ok())
                .and_then(|location| location.sanitized())
        } else {
            None
        };
        Self {
            location: Arc::new(RwLock::new(location)),
            persistent,
        }
    }

    pub fn location(&self) -> Option<GpsLocation> {
        self.location.read().clone()
    }

    pub fn record(&self, location: &GpsLocation) {
        *self.location.write() = Some(location.clone());

        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(write_tx) = self.write_tx.as_ref() else {
                return;
            };
            let now = location.timestamp;
            let previous = self.last_enqueued_at.load(Ordering::Relaxed);
            if previous != 0 && now.saturating_sub(previous) < SAVE_INTERVAL_SECS {
                return;
            }
            if write_tx.try_send(location.clone()).is_ok() {
                self.last_enqueued_at.store(now, Ordering::Relaxed);
            }
        }

        #[cfg(target_arch = "wasm32")]
        if self.persistent {
            if let Ok(bytes) = serde_json::to_vec(location) {
                platform::web_store::queue_save_bytes(WEB_RECORD_ID, bytes);
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write_location_cache(path: &std::path::Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("encfx.tmp");
    let mut file = fs::File::create(&temporary)?;
    std::io::Write::write_all(&mut file, bytes)?;
    file.sync_all()?;
    let backup = path.with_extension("encfx.bak");
    let had_existing = path.exists();
    if had_existing {
        let _ = fs::remove_file(&backup);
        fs::rename(path, &backup)?;
    }
    if let Err(error) = fs::rename(&temporary, path) {
        if had_existing {
            let _ = fs::rename(&backup, path);
        }
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}
