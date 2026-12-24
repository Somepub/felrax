#[cfg(not(target_arch = "wasm32"))]
use super::ROUTE_FLUSH_INTERVAL;
use super::{RouteState, RouteStateHandle};
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Condvar, Mutex as StdMutex};

#[cfg(not(target_arch = "wasm32"))]
use crate::platform::secure_storage;
#[cfg(not(target_arch = "wasm32"))]
use zeroize::Zeroizing;

#[cfg(not(target_arch = "wasm32"))]
const ROUTE_HISTORY_SCHEMA_VERSION: u32 = 1;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct PersistedRouteHistory {
    schema_version: u32,
    state: RouteState,
}

#[cfg_attr(target_arch = "wasm32", derive(Default))]
pub struct RouteHistoryStore {
    #[cfg(not(target_arch = "wasm32"))]
    path: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Arc<(StdMutex<bool>, Condvar)>,
    #[cfg(not(target_arch = "wasm32"))]
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<std::thread::JoinHandle<()>>,
    #[cfg(not(target_arch = "wasm32"))]
    restore_rx: Option<crossbeam_channel::Receiver<Option<RouteState>>>,
    #[cfg(not(target_arch = "wasm32"))]
    restore_ready: Arc<std::sync::atomic::AtomicBool>,
}

impl RouteHistoryStore {
    pub fn open(data_dir: Option<PathBuf>, persistent: bool, state: RouteStateHandle) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = persistent
                .then_some(data_dir)
                .flatten()
                .map(|dir| dir.join("pli-routes.encfx"));
            let pending = Arc::new((StdMutex::new(false), Condvar::new()));
            let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let restore_ready = Arc::new(std::sync::atomic::AtomicBool::new(path.is_none()));
            let (restore_tx, restore_rx) = crossbeam_channel::bounded(1);
            let restore_worker = path.as_ref().and_then(|path| {
                let path = path.clone();
                std::thread::Builder::new()
                    .name("felrax-route-restore".to_owned())
                    .spawn(move || {
                        let _ = restore_tx.send(load_route_state_for_restore(&path));
                    })
                    .ok()
            });
            let restore_rx = if restore_worker.is_some() {
                Some(restore_rx)
            } else {
                restore_ready.store(true, std::sync::atomic::Ordering::Release);
                None
            };
            let worker = path.as_ref().and_then(|path| {
                let pending = Arc::clone(&pending);
                let shutdown = Arc::clone(&shutdown);
                let restore_ready = Arc::clone(&restore_ready);
                let state = Arc::clone(&state);
                let path = path.clone();
                std::thread::Builder::new()
                    .name("felrax-route-persistence".to_owned())
                    .spawn(move || route_writer_loop(path, state, pending, shutdown, restore_ready))
                    .ok()
            });
            Self {
                path,
                pending,
                shutdown,
                worker,
                restore_rx,
                restore_ready,
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = (data_dir, persistent, state);
            Self {}
        }
    }

    pub fn poll_restore(&self, state: &mut RouteState) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = state;
            false
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(receiver) = self.restore_rx.as_ref() else {
                return false;
            };
            let restored = match receiver.try_recv() {
                Ok(restored) => restored,
                Err(crossbeam_channel::TryRecvError::Empty) => return false,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.restore_ready
                        .store(true, std::sync::atomic::Ordering::Release);
                    return false;
                }
            };
            let Some(restored) = restored else {
                self.restore_ready
                    .store(true, std::sync::atomic::Ordering::Release);
                return false;
            };
            state.merge_restored(restored);
            self.restore_ready
                .store(true, std::sync::atomic::Ordering::Release);
            log::debug!(
                "Restored route history tracks={} points={}",
                state.tracks.len(),
                state
                    .tracks
                    .values()
                    .map(|track| track.points.len())
                    .sum::<usize>()
            );
            true
        }
    }

    pub fn queue(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.path.is_some() {
            let (pending, wake) = &*self.pending;
            if let Ok(mut dirty) = pending.lock() {
                *dirty = true;
                wake.notify_one();
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for RouteHistoryStore {
    fn drop(&mut self) {
        self.shutdown
            .store(true, std::sync::atomic::Ordering::Release);
        self.pending.1.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn load_route_history(path: &std::path::Path) -> Result<PersistedRouteHistory, String> {
    let protected = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let plaintext = secure_storage::unprotect(&protected)
        .map_err(|error| format!("unable to decrypt {}: {error}", path.display()))?;
    let plaintext = Zeroizing::new(plaintext);
    serde_json::from_slice(&plaintext)
        .map_err(|error| format!("invalid route history {}: {error}", path.display()))
}

#[cfg(not(target_arch = "wasm32"))]
fn load_route_state_for_restore(path: &std::path::Path) -> Option<RouteState> {
    let started = std::time::Instant::now();
    let persisted = match load_route_history(path) {
        Ok(persisted) if persisted.schema_version == ROUTE_HISTORY_SCHEMA_VERSION => persisted,
        Ok(persisted) => {
            log::warn!(
                "Ignoring route history schema={} expected={ROUTE_HISTORY_SCHEMA_VERSION}",
                persisted.schema_version
            );
            return None;
        }
        Err(error) => {
            let backup = path.with_extension("encfx.bak");
            match load_route_history(&backup) {
                Ok(persisted) if persisted.schema_version == ROUTE_HISTORY_SCHEMA_VERSION => {
                    log::warn!("Recovered route history from {}", backup.display());
                    persisted
                }
                Ok(persisted) => {
                    log::warn!(
                        "Ignoring route history backup schema={} expected={ROUTE_HISTORY_SCHEMA_VERSION}",
                        persisted.schema_version
                    );
                    return None;
                }
                Err(backup_error)
                    if !error.contains("not found") || !backup_error.contains("not found") =>
                {
                    log::warn!(
                        "Unable to restore route history (primary: {}; backup: {})",
                        error,
                        backup_error
                    );
                    return None;
                }
                Err(_) => return None,
            }
        }
    };
    let mut state = persisted.state;
    state.normalize();
    log::debug!(
        "Route history loaded in {}ms",
        started.elapsed().as_millis()
    );
    Some(state)
}

#[cfg(not(target_arch = "wasm32"))]
fn route_writer_loop(
    path: PathBuf,
    state: RouteStateHandle,
    pending: Arc<(StdMutex<bool>, Condvar)>,
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    restore_ready: Arc<std::sync::atomic::AtomicBool>,
) {
    loop {
        let dirty = {
            let (lock, wake) = &*pending;
            let mut dirty = match lock.lock() {
                Ok(value) => value,
                Err(_) => return,
            };
            while !*dirty && !shutdown.load(std::sync::atomic::Ordering::Acquire) {
                dirty = match wake.wait(dirty) {
                    Ok(value) => value,
                    Err(_) => return,
                };
            }
            if !*dirty && shutdown.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            *dirty = false;
            true
        };
        if !dirty {
            continue;
        }
        std::thread::sleep(ROUTE_FLUSH_INTERVAL);
        while !restore_ready.load(std::sync::atomic::Ordering::Acquire)
            && !shutdown.load(std::sync::atomic::Ordering::Acquire)
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if shutdown.load(std::sync::atomic::Ordering::Acquire) {
            break;
        }
        let snapshot = {
            let (lock, _) = &*pending;
            if let Ok(mut dirty) = lock.lock()
                && *dirty
            {
                *dirty = false;
            }
            PersistedRouteHistory {
                schema_version: ROUTE_HISTORY_SCHEMA_VERSION,
                state: state.read().clone(),
            }
        };
        if let Err(error) = write_route_history(&path, &snapshot) {
            log::error!("Unable to save route history {}: {error}", path.display());
        }
        if shutdown.load(std::sync::atomic::Ordering::Acquire) {
            break;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write_route_history(
    path: &std::path::Path,
    snapshot: &PersistedRouteHistory,
) -> Result<(), String> {
    let json = serde_json::to_vec(snapshot).map_err(|error| format!("serialize: {error}"))?;
    let protected = secure_storage::protect(&json).map_err(|error| format!("encrypt: {error}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("create directory: {error}"))?;
    }
    let temporary = path.with_extension("encfx.tmp");
    let backup = path.with_extension("encfx.bak");
    std::fs::write(&temporary, protected).map_err(|error| format!("write temp: {error}"))?;
    if path.exists() {
        let _ = std::fs::remove_file(&backup);
        std::fs::rename(path, &backup).map_err(|error| format!("backup old file: {error}"))?;
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        if backup.exists() {
            let _ = std::fs::rename(&backup, path);
        }
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("install snapshot: {error}"));
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for RouteHistoryStore {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                path: None,
                pending: Arc::new((StdMutex::new(false), Condvar::new())),
                shutdown: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                worker: None,
                restore_rx: None,
                restore_ready: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {}
        }
    }
}
