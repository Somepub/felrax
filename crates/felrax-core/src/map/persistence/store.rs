#[cfg(not(target_arch = "wasm32"))]
use super::COMPACT_MAX_RECORDS;
#[cfg(target_arch = "wasm32")]
use super::LoadedCache;
#[cfg(not(target_arch = "wasm32"))]
use super::record::{flush_changes, load_records};
use super::{CacheState, LocalMapCheckpointStore};
#[cfg(target_arch = "wasm32")]
use super::{WEB_FLUSH_DELAY, WEB_RECORD_ID};
#[cfg(target_arch = "wasm32")]
use crate::felrax_message::{LocalMapBatch, LocalReplayCheckpoint};
use crate::map::{
    MapObjectInfo, MapObjectPayload,
    persistence_metrics::{CacheMetrics, LocalPersistenceSnapshot},
};
use parking_lot::RwLock;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[cfg(target_arch = "wasm32")]
use super::super::persistence_codec::{CACHE_VERSION, decode_batch, encode_object, with_integrity};
#[cfg(target_arch = "wasm32")]
use crate::platform::web_store;
#[cfg(target_arch = "wasm32")]
use prost::Message as _;

pub(crate) struct LocalMapStore {
    state: Arc<RwLock<CacheState>>,
    metrics: Arc<CacheMetrics>,
    wake: crossbeam_channel::Sender<()>,
    restore: crossbeam_channel::Receiver<Vec<MapObjectInfo>>,
    persistent: bool,
    ready: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    ready_sender: tokio::sync::watch::Sender<bool>,
    #[cfg(not(target_arch = "wasm32"))]
    ready_events: tokio::sync::watch::Receiver<bool>,
    #[cfg(not(target_arch = "wasm32"))]
    shutdown: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<std::thread::JoinHandle<()>>,
    runtime_waker: Arc<RwLock<Option<crossbeam_channel::Sender<()>>>>,
    #[cfg(target_arch = "wasm32")]
    dirty_since: parking_lot::Mutex<Option<web_time::Instant>>,
}

struct LocalMapStoreParts {
    state: Arc<RwLock<CacheState>>,
    metrics: Arc<CacheMetrics>,
    wake: crossbeam_channel::Sender<()>,
    restore: crossbeam_channel::Receiver<Vec<MapObjectInfo>>,
    persistent: bool,
    ready: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    ready_sender: tokio::sync::watch::Sender<bool>,
    #[cfg(not(target_arch = "wasm32"))]
    ready_events: tokio::sync::watch::Receiver<bool>,
    #[cfg(not(target_arch = "wasm32"))]
    shutdown: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<std::thread::JoinHandle<()>>,
    runtime_waker: Arc<RwLock<Option<crossbeam_channel::Sender<()>>>>,
}
#[cfg(not(target_arch = "wasm32"))]
struct CacheWorkerParts {
    path: PathBuf,
    state: Arc<RwLock<CacheState>>,
    metrics: Arc<CacheMetrics>,
    ready: Arc<AtomicBool>,
    ready_sender: tokio::sync::watch::Sender<bool>,
    receiver: crossbeam_channel::Receiver<()>,
    restore: crossbeam_channel::Sender<Vec<MapObjectInfo>>,
    runtime_waker: Arc<RwLock<Option<crossbeam_channel::Sender<()>>>>,
    shutdown: Arc<AtomicBool>,
}

impl LocalMapStore {
    pub fn open(directory: Option<PathBuf>, persistent: bool) -> Self {
        let state = Arc::new(RwLock::new(CacheState::default()));
        let metrics = Arc::new(CacheMetrics::default());
        let ready = Arc::new(AtomicBool::new(false));
        #[cfg(not(target_arch = "wasm32"))]
        let (ready_sender, ready_events) = tokio::sync::watch::channel(false);
        #[cfg(not(target_arch = "wasm32"))]
        let shutdown = Arc::new(AtomicBool::new(false));
        let runtime_waker = Arc::new(RwLock::new(None));
        let (wake, receiver) = crossbeam_channel::bounded(1);
        let (restore_sender, restore) = crossbeam_channel::bounded(1);

        #[cfg(not(target_arch = "wasm32"))]
        if let Some(directory) = directory {
            let path = directory.join("map-objects.encfx");
            log::debug!(
                "Local map cache loading in background path={}",
                path.display()
            );
            let worker = spawn_loader_and_writer(CacheWorkerParts {
                path,
                state: state.clone(),
                metrics: metrics.clone(),
                ready: ready.clone(),
                ready_sender: ready_sender.clone(),
                receiver,
                restore: restore_sender,
                runtime_waker: runtime_waker.clone(),
                shutdown: shutdown.clone(),
            });
            return Self::from_parts(LocalMapStoreParts {
                state,
                metrics,
                wake,
                restore,
                persistent,
                ready,
                ready_sender,
                ready_events,
                shutdown,
                worker,
                runtime_waker,
            });
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = directory;
            drop(receiver);
            if persistent {
                spawn_web_loader(
                    state.clone(),
                    ready.clone(),
                    restore_sender,
                    runtime_waker.clone(),
                );
            } else {
                drop(restore_sender);
                ready.store(true, Ordering::Release);
            }
            Self::from_parts(LocalMapStoreParts {
                state,
                metrics,
                wake,
                restore,
                persistent,
                ready,
                #[cfg(not(target_arch = "wasm32"))]
                ready_sender,
                #[cfg(not(target_arch = "wasm32"))]
                ready_events,
                #[cfg(not(target_arch = "wasm32"))]
                shutdown,
                #[cfg(not(target_arch = "wasm32"))]
                worker: None,
                runtime_waker,
            })
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            drop(receiver);
            drop(restore_sender);
            ready.store(true, Ordering::Release);
            ready_sender.send_replace(true);
            Self::from_parts(LocalMapStoreParts {
                state,
                metrics,
                wake,
                restore,
                persistent,
                ready,
                ready_sender,
                ready_events,
                shutdown,
                worker: None,
                runtime_waker,
            })
        }
    }

    fn from_parts(parts: LocalMapStoreParts) -> Self {
        let LocalMapStoreParts {
            state,
            metrics,
            wake,
            restore,
            persistent,
            ready,
            #[cfg(not(target_arch = "wasm32"))]
            ready_sender,
            #[cfg(not(target_arch = "wasm32"))]
            ready_events,
            #[cfg(not(target_arch = "wasm32"))]
            shutdown,
            #[cfg(not(target_arch = "wasm32"))]
            worker,
            runtime_waker,
        } = parts;
        Self {
            state,
            metrics,
            wake,
            restore,
            persistent,
            ready,
            #[cfg(not(target_arch = "wasm32"))]
            ready_sender,
            #[cfg(not(target_arch = "wasm32"))]
            ready_events,
            #[cfg(not(target_arch = "wasm32"))]
            shutdown,
            #[cfg(not(target_arch = "wasm32"))]
            worker,
            runtime_waker,
            #[cfg(target_arch = "wasm32")]
            dirty_since: parking_lot::Mutex::new(None),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn poll_flush(&self) {
        if !self.persistent {
            return;
        }
        let pending = {
            let state = self.state.read();
            state.replace_file
                || !state.dirty.is_empty()
                || !state.removed.is_empty()
                || !state.dirty_replay_checkpoints.is_empty()
                || !state.removed_replay_checkpoints.is_empty()
        };
        if !pending {
            *self.dirty_since.lock() = None;
            return;
        }

        let waited = {
            let mut since = self.dirty_since.lock();
            if since.is_none() {
                *since = Some(web_time::Instant::now());
            }
            match since.as_ref() {
                Some(first) => first.elapsed(),
                None => Duration::ZERO,
            }
        };
        if waited < WEB_FLUSH_DELAY {
            return;
        }
        *self.dirty_since.lock() = None;
        let started = web_time::Instant::now();

        let upserts = {
            let mut state = self.state.write();
            state.replace_file = false;
            state.dirty.clear();
            state.removed.clear();
            state.dirty_replay_checkpoints.clear();
            state.removed_replay_checkpoints.clear();
            state
                .entries
                .values()
                .filter_map(encode_object)
                .collect::<Vec<_>>()
        };

        let replay_checkpoints = self
            .state
            .read()
            .replay_checkpoints
            .iter()
            .map(|(server_id, replay_cache)| LocalReplayCheckpoint {
                server_id: server_id.clone(),
                replay_cache: replay_cache.clone(),
            })
            .collect();

        let batch = with_integrity(LocalMapBatch {
            version: CACHE_VERSION,
            upserts,
            removed_ids: Vec::new(),
            checksum: Vec::new(),
            record_count: 0,
            replay_checkpoints,
            removed_replay_checkpoint_ids: Vec::new(),
        });
        web_store::queue_save_bytes(WEB_RECORD_ID, batch.encode_to_vec());
        self.metrics.pending.store(0, Ordering::Relaxed);
        self.metrics
            .last_flush_ms
            .store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn poll_flush(&self) {}

    pub fn objects(&self) -> Vec<MapObjectInfo> {
        self.state.read().entries.values().cloned().collect()
    }

    pub fn checkpoint_store(&self) -> LocalMapCheckpointStore {
        LocalMapCheckpointStore {
            state: self.state.clone(),
            metrics: self.metrics.clone(),
            wake: self.wake.clone(),
            ready: self.ready.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            ready_events: self.ready_events.clone(),
            persistent: self.persistent,
        }
    }

    pub(crate) fn set_runtime_waker(&self, wake_tx: crossbeam_channel::Sender<()>) {
        *self.runtime_waker.write() = Some(wake_tx.clone());
        #[cfg(not(target_arch = "wasm32"))]
        let is_ready = *self.ready_sender.borrow();
        #[cfg(target_arch = "wasm32")]
        let is_ready = self.ready.load(Ordering::Acquire);
        if is_ready {
            let _ = wake_tx.try_send(());
        }
    }

    pub fn take_restored_objects(&self) -> Option<Vec<MapObjectInfo>> {
        self.restore.try_recv().ok()
    }

    pub fn has_restored_objects_pending(&self) -> bool {
        !self.restore.is_empty()
    }

    pub fn upsert(&self, info: MapObjectInfo) {
        if matches!(info.payload, MapObjectPayload::SelfMarker(_)) {
            return;
        }
        let uid = info.object_id.clone();
        let mut state = self.state.write();
        state.entries.insert(uid.clone(), info);
        state.removed.remove(&uid);
        state.dirty.insert(uid);
        self.update_pending(&state);
        drop(state);
        let _ = self.wake.try_send(());
    }

    pub fn remove(&self, uid: &str) {
        let mut state = self.state.write();
        if state.entries.remove(uid).is_none() {
            return;
        }
        state.dirty.remove(uid);
        state.removed.insert(uid.to_owned());
        self.update_pending(&state);
        drop(state);
        let _ = self.wake.try_send(());
    }

    pub fn clear(&self) -> usize {
        let mut state = self.state.write();
        let removed = state.entries.len();
        state.entries.clear();
        state.dirty.clear();
        state.removed.clear();
        state.replay_checkpoints.clear();
        state.dirty_replay_checkpoints.clear();
        state.removed_replay_checkpoints.clear();
        state.replace_file = true;
        self.update_pending(&state);
        drop(state);
        let _ = self.wake.try_send(());
        removed
    }

    pub fn persistence_snapshot(&self) -> LocalPersistenceSnapshot {
        LocalPersistenceSnapshot {
            pending: self.metrics.pending.load(Ordering::Relaxed),
            last_flush_ms: self.metrics.last_flush_ms.load(Ordering::Relaxed),
        }
    }

    fn update_pending(&self, state: &CacheState) {
        self.metrics
            .pending
            .store(pending_count(state), Ordering::Relaxed);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for LocalMapStore {
    fn drop(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };
        self.shutdown.store(true, Ordering::Release);
        let _ = self.wake.try_send(());
        if worker.join().is_err() {
            log::error!("Local map cache worker panicked during shutdown");
        }
    }
}

pub(super) fn pending_count(state: &CacheState) -> usize {
    state.dirty.len()
        + state.removed.len()
        + state.dirty_replay_checkpoints.len()
        + state.removed_replay_checkpoints.len()
        + usize::from(state.replace_file)
}

#[cfg(target_arch = "wasm32")]
fn spawn_web_loader(
    state: Arc<RwLock<CacheState>>,
    ready: Arc<AtomicBool>,
    restore: crossbeam_channel::Sender<Vec<MapObjectInfo>>,
    runtime_waker: Arc<RwLock<Option<crossbeam_channel::Sender<()>>>>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let started = web_time::Instant::now();
        let loaded = match web_store::load(WEB_RECORD_ID).await {
            Some(bytes) => decode_batch(&bytes),
            None => LoadedCache::default(),
        };

        let mut restored = Vec::with_capacity(loaded.entries.len());
        {
            let mut state = state.write();
            // Edits can arrive while IndexedDB is reading. Keep their upserts and removals.
            if !state.replace_file {
                for (uid, info) in loaded.entries {
                    if !state.entries.contains_key(&uid) && !state.removed.contains(&uid) {
                        state.entries.insert(uid, info.clone());
                        restored.push(info);
                    }
                }
                for (server_id, replay_cache) in loaded.replay_checkpoints {
                    if !state.dirty_replay_checkpoints.contains(&server_id)
                        && !state.removed_replay_checkpoints.contains(&server_id)
                    {
                        state.replay_checkpoints.insert(server_id, replay_cache);
                    }
                }
            }
        }
        log::info!(
            "local map cache ready from IndexedDB objects={} elapsed_ms={}",
            restored.len(),
            started.elapsed().as_millis()
        );
        let _ = restore.try_send(restored);
        ready.store(true, Ordering::Release);
        if let Some(wake_tx) = runtime_waker.read().as_ref() {
            let _ = wake_tx.try_send(());
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_loader_and_writer(parts: CacheWorkerParts) -> Option<std::thread::JoinHandle<()>> {
    let CacheWorkerParts {
        path,
        state,
        metrics,
        ready,
        ready_sender,
        receiver,
        restore,
        runtime_waker,
        shutdown,
    } = parts;
    let ready_on_failure = ready.clone();
    let ready_sender_on_failure = ready_sender.clone();
    let runtime_waker_on_failure = runtime_waker.clone();
    match std::thread::Builder::new()
        .name("felrax-map-cache".to_owned())
        .spawn(move || {
            let started = web_time::Instant::now();
            let mut loaded = load_records(&path);
            let journal_records = loaded.cache.records;
            metrics
                .journal_records
                .store(journal_records, Ordering::Relaxed);
            if journal_records > COMPACT_MAX_RECORDS {
                loaded.replace_file = true;
            }
            let mut restored = Vec::with_capacity(loaded.cache.entries.len());
            {
                let mut state = state.write();
                if !state.replace_file {
                    // Startup loading races with live edits. Do not resurrect
                    // objects removed or replaced in memory while disk was read.
                    for (uid, info) in loaded.cache.entries {
                        if !state.entries.contains_key(&uid) && !state.removed.contains(&uid) {
                            state.entries.insert(uid, info.clone());
                            restored.push(info);
                        }
                    }
                    for (server_id, replay_cache) in loaded.cache.replay_checkpoints {
                        if !state.dirty_replay_checkpoints.contains(&server_id)
                            && !state.removed_replay_checkpoints.contains(&server_id)
                        {
                            state.replay_checkpoints.insert(server_id, replay_cache);
                        }
                    }
                }
                if loaded.replace_file {
                    state.replace_file = true;
                }
            }
            log::debug!(
                "Local map cache ready objects={} records={} elapsed_ms={} path={}",
                restored.len(),
                journal_records,
                started.elapsed().as_millis(),
                path.display()
            );
            let _ = restore.send(restored);
            ready.store(true, Ordering::Release);
            ready_sender.send_replace(true);
            if let Some(wake_tx) = runtime_waker.read().as_ref() {
                let _ = wake_tx.try_send(());
            }

            if loaded.replace_file
                && let Err(error) = flush_changes(&path, &state, &metrics)
            {
                log::warn!("Unable to replace unreadable local map cache: {error}");
            }

            while receiver.recv().is_ok() {
                while receiver.recv_timeout(Duration::from_millis(150)).is_ok() {}
                if let Err(error) = flush_changes(&path, &state, &metrics) {
                    log::warn!("Unable to persist local map objects: {error}");
                }
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
            }
            if let Err(error) = flush_changes(&path, &state, &metrics) {
                log::error!("Unable to flush local map cache during shutdown: {error}");
            }
        }) {
        Ok(worker) => Some(worker),
        Err(error) => {
            log::error!("Unable to start local map cache worker: {error}");
            ready_on_failure.store(true, Ordering::Release);
            ready_sender_on_failure.send_replace(true);
            if let Some(wake_tx) = runtime_waker_on_failure.read().as_ref() {
                let _ = wake_tx.try_send(());
            }
            None
        }
    }
}
