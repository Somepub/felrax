//! Background restore and protected append-only journal for map objects and replay checkpoints.
//! Disk restoration merges beneath newer in-memory changes. Writer flushes drain
//! dirty IDs under the state lock, perform protection/I/O outside it, and requeue
//! changes on append failure. This local format is never a group wire message.

use super::persistence_codec::CACHE_VERSION;
use super::persistence_metrics::{CacheMetrics, LocalPersistenceSnapshot};
use crate::{
    felrax_message::{LocalMapBatch, LocalReplayCheckpoint},
    map::{MapObjectInfo, MapObjectPayload},
};
use parking_lot::RwLock;
use prost::Message as _;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[cfg(target_arch = "wasm32")]
use super::persistence_codec::decode_batch;

#[cfg(not(target_arch = "wasm32"))]
use super::persistence_codec::{decode_object, encode_object, valid_integrity, with_integrity};

#[cfg(target_arch = "wasm32")]
use super::persistence_codec::{encode_object, with_integrity};

#[cfg(not(target_arch = "wasm32"))]
use crate::felrax_message::LocalMapObject;

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
use crate::platform::secure_storage;

#[cfg(target_arch = "wasm32")]
use crate::platform::web_store;

#[cfg(target_arch = "wasm32")]
const WEB_RECORD_ID: &str = "felrax.map-objects";

#[cfg(target_arch = "wasm32")]
const WEB_FLUSH_DELAY: Duration = Duration::from_millis(750);

#[cfg(not(target_arch = "wasm32"))]
const COMPACT_MIN_BYTES: u64 = 64 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const COMPACT_MAX_RECORDS: u64 = 64;

#[cfg(not(target_arch = "wasm32"))]
const MAX_RECORD_BYTES: usize = 256 * 1024 * 1024;

#[derive(Default)]
struct CacheState {
    entries: HashMap<String, MapObjectInfo>,
    dirty: HashSet<String>,
    removed: HashSet<String>,
    replay_checkpoints: HashMap<String, Vec<u8>>,
    dirty_replay_checkpoints: HashSet<String>,
    removed_replay_checkpoints: HashSet<String>,
    replace_file: bool,
}

#[derive(Default)]
pub(crate) struct LoadedCache {
    pub(crate) entries: HashMap<String, MapObjectInfo>,
    pub(crate) replay_checkpoints: HashMap<String, Vec<u8>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) records: u64,
}

#[cfg(not(target_arch = "wasm32"))]
struct CacheLoad {
    cache: LoadedCache,
    replace_file: bool,
}

#[cfg(not(target_arch = "wasm32"))]
struct PersistedCache {
    entries: Vec<LocalMapObject>,
    replay_checkpoints: Vec<LocalReplayCheckpoint>,
}

#[derive(Clone)]
pub struct LocalMapCheckpointStore {
    state: Arc<RwLock<CacheState>>,
    metrics: Arc<CacheMetrics>,
    wake: crossbeam_channel::Sender<()>,
    ready: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    ready_events: tokio::sync::watch::Receiver<bool>,
    persistent: bool,
}

impl LocalMapCheckpointStore {
    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) async fn wait_until_ready(&self) {
        let mut ready_events = self.ready_events.clone();
        while !self.is_ready() {
            if ready_events.changed().await.is_err() {
                return;
            }
        }
    }

    pub fn load(&self, server_id: &str) -> Option<Vec<u8>> {
        // A missing cursor is meaningful only after the local journal has been restored.
        if !self.persistent || !self.is_ready() {
            return None;
        }
        self.state.read().replay_checkpoints.get(server_id).cloned()
    }

    pub fn save(&self, server_id: String, replay_cache: Vec<u8>) {
        if !self.persistent || replay_cache.is_empty() {
            return;
        }
        let mut state = self.state.write();
        state
            .replay_checkpoints
            .insert(server_id.clone(), replay_cache);
        state.removed_replay_checkpoints.remove(&server_id);
        state.dirty_replay_checkpoints.insert(server_id);
        self.metrics
            .pending
            .store(pending_count(&state), Ordering::Relaxed);
        drop(state);
        let _ = self.wake.try_send(());
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn clear_replay_checkpoints(&self) {
        if !self.persistent || !self.is_ready() {
            return;
        }
        let mut state = self.state.write();
        let removed = state.replay_checkpoints.keys().cloned().collect::<Vec<_>>();
        state.replay_checkpoints.clear();
        state.dirty_replay_checkpoints.clear();
        state.removed_replay_checkpoints.extend(removed);
        self.metrics
            .pending
            .store(pending_count(&state), Ordering::Relaxed);
        drop(state);
        let _ = self.wake.try_send(());
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn retain_server_replay_checkpoints(
        &self,
        server_id: &str,
        retained_ids: &[String],
    ) {
        if !self.persistent || !self.is_ready() {
            return;
        }
        let prefix = format!("{server_id}::");
        let mut state = self.state.write();
        let removed = state
            .replay_checkpoints
            .keys()
            .filter(|checkpoint_id| {
                (checkpoint_id.as_str() == server_id || checkpoint_id.starts_with(&prefix))
                    && !retained_ids.contains(checkpoint_id)
            })
            .cloned()
            .collect::<Vec<_>>();
        for checkpoint_id in removed {
            state.replay_checkpoints.remove(&checkpoint_id);
            state.dirty_replay_checkpoints.remove(&checkpoint_id);
            state.removed_replay_checkpoints.insert(checkpoint_id);
        }
        self.metrics
            .pending
            .store(pending_count(&state), Ordering::Relaxed);
        drop(state);
        let _ = self.wake.try_send(());
    }
}

pub struct LocalMapStore {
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

fn pending_count(state: &CacheState) -> usize {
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

#[cfg(not(target_arch = "wasm32"))]
fn current_cache(state: &CacheState) -> PersistedCache {
    PersistedCache {
        entries: state.entries.values().filter_map(encode_object).collect(),
        replay_checkpoints: state
            .replay_checkpoints
            .iter()
            .map(|(server_id, replay_cache)| LocalReplayCheckpoint {
                server_id: server_id.clone(),
                replay_cache: replay_cache.clone(),
            })
            .collect(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn flush_changes(
    path: &Path,
    state: &RwLock<CacheState>,
    metrics: &CacheMetrics,
) -> Result<(), String> {
    let started = web_time::Instant::now();
    // Capture one flush under the lock, then release it before encryption and
    // filesystem operations so map edits are not blocked by storage latency.
    let (replace_file, batch, current) = {
        let mut state = state.write();
        if !state.replace_file
            && state.dirty.is_empty()
            && state.removed.is_empty()
            && state.dirty_replay_checkpoints.is_empty()
            && state.removed_replay_checkpoints.is_empty()
        {
            metrics.pending.store(0, Ordering::Relaxed);
            return Ok(());
        }
        let replace_file = std::mem::take(&mut state.replace_file);
        let dirty = state.dirty.drain().collect::<Vec<_>>();
        let upserts = dirty
            .into_iter()
            .filter_map(|uid| state.entries.get(&uid).and_then(encode_object))
            .collect();
        let removed_ids = state.removed.drain().collect();
        let dirty_replay_checkpoints = state.dirty_replay_checkpoints.drain().collect::<Vec<_>>();
        let replay_checkpoints = dirty_replay_checkpoints
            .into_iter()
            .filter_map(|server_id| {
                state
                    .replay_checkpoints
                    .get(&server_id)
                    .map(|replay_cache| LocalReplayCheckpoint {
                        server_id,
                        replay_cache: replay_cache.clone(),
                    })
            })
            .collect();
        let removed_replay_checkpoint_ids = state.removed_replay_checkpoints.drain().collect();
        let current = current_cache(&state);
        (
            replace_file,
            with_integrity(LocalMapBatch {
                version: CACHE_VERSION,
                upserts,
                removed_ids,
                checksum: Vec::new(),
                record_count: 0,
                replay_checkpoints,
                removed_replay_checkpoint_ids,
            }),
            current,
        )
    };

    if replace_file {
        if let Err(error) = compact(path, current) {
            state.write().replace_file = true;
            return Err(error);
        }
        metrics.journal_records.store(1, Ordering::Relaxed);
        metrics.pending.store(0, Ordering::Relaxed);
        metrics
            .last_flush_ms
            .store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
        return Ok(());
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    if let Err(error) = append_record(path, &batch) {
        // The batch left the dirty sets before I/O; restore its IDs so a failed
        // append does not silently turn pending memory state into a clean store.
        let mut state = state.write();
        for object in &batch.upserts {
            state.dirty.insert(object.object_id.clone());
        }
        for uid in &batch.removed_ids {
            state.removed.insert(uid.clone());
        }
        for checkpoint in &batch.replay_checkpoints {
            state
                .dirty_replay_checkpoints
                .insert(checkpoint.server_id.clone());
        }
        for server_id in &batch.removed_replay_checkpoint_ids {
            state.removed_replay_checkpoints.insert(server_id.clone());
        }
        return Err(error);
    }

    let length = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let estimated_current = current
        .entries
        .iter()
        .map(LocalMapObject::encoded_len)
        .sum::<usize>()
        .saturating_add(
            current
                .replay_checkpoints
                .iter()
                .map(LocalReplayCheckpoint::encoded_len)
                .sum::<usize>(),
        ) as u64;
    let journal_records = metrics.journal_records.fetch_add(1, Ordering::Relaxed) + 1;
    if journal_records > COMPACT_MAX_RECORDS
        || length > COMPACT_MIN_BYTES.max(estimated_current.saturating_mul(3))
    {
        compact(path, current)?;
        metrics.journal_records.store(1, Ordering::Relaxed);
    }
    metrics
        .pending
        .store(pending_count(&state.read()), Ordering::Relaxed);
    metrics
        .last_flush_ms
        .store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn append_record(path: &Path, batch: &LocalMapBatch) -> Result<(), String> {
    use std::io::Write as _;

    let protected = secure_storage::protect(&batch.encode_to_vec())
        .map_err(|error| format!("unable to protect local map batch before writing: {error}"))?;
    let length: u32 = protected
        .len()
        .try_into()
        .map_err(|_| "local map batch is too large".to_owned())?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| error.to_string())?;
    file.write_all(&length.to_le_bytes())
        .and_then(|_| file.write_all(&protected))
        .and_then(|_| file.sync_data())
        .map_err(|error| error.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn compact(path: &Path, current: PersistedCache) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    let backup = path.with_extension("bak");
    let batch = with_integrity(LocalMapBatch {
        version: CACHE_VERSION,
        upserts: current.entries,
        removed_ids: Vec::new(),
        checksum: Vec::new(),
        record_count: 0,
        replay_checkpoints: current.replay_checkpoints,
        removed_replay_checkpoint_ids: Vec::new(),
    });
    if temporary.exists() {
        let _ = std::fs::remove_file(&temporary);
    }
    append_record(&temporary, &batch)?;
    if path.exists() {
        if backup.exists() {
            let _ = std::fs::remove_file(&backup);
        }
        std::fs::rename(path, &backup).map_err(|error| error.to_string())?;
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        if backup.exists() {
            let _ = std::fs::rename(&backup, path);
        }
        return Err(error.to_string());
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn load_records(path: &Path) -> CacheLoad {
    use std::io::Read as _;
    let backup = path.with_extension("bak");
    let read = |candidate: &Path| -> Option<(LoadedCache, bool, bool)> {
        let mut file = match std::fs::File::open(candidate) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => {
                log::warn!(
                    "Unable to open local map cache {}: {error}",
                    candidate.display()
                );
                return Some((LoadedCache::default(), false, false));
            }
        };
        let mut loaded = LoadedCache::default();
        loop {
            let mut first = [0_u8; 1];
            let bytes_read = match file.read(&mut first) {
                Ok(bytes_read) => bytes_read,
                Err(error) => {
                    log::warn!(
                        "Unable to read local map cache {}: {error}",
                        candidate.display()
                    );
                    return Some((loaded, false, false));
                }
            };
            if bytes_read == 0 {
                return Some((loaded, true, false));
            }
            let mut length = [0_u8; 4];
            length[0] = first[0];
            if file.read_exact(&mut length[1..]).is_err() {
                log::warn!(
                    "Rejecting truncated local map cache record header {}",
                    candidate.display()
                );
                return Some((loaded, false, false));
            }
            let length = u32::from_le_bytes(length) as usize;
            if length == 0 || length > MAX_RECORD_BYTES {
                log::warn!(
                    "Rejecting corrupt local map cache record {} length={length}",
                    candidate.display()
                );
                return Some((loaded, false, false));
            }
            let mut protected = vec![0_u8; length];
            if file.read_exact(&mut protected).is_err() {
                log::warn!(
                    "Rejecting truncated local map cache record {}",
                    candidate.display()
                );
                return Some((loaded, false, false));
            }
            let bytes = match secure_storage::unprotect(&protected) {
                Ok(bytes) => bytes,
                Err(error) => {
                    log::warn!(
                        "Unable to decrypt local map cache {}: {error}",
                        candidate.display()
                    );
                    let unsupported_envelope =
                        error.starts_with("Unsupported Linux profile version ");
                    return Some((loaded, false, unsupported_envelope));
                }
            };
            let batch = match LocalMapBatch::decode(bytes.as_slice()) {
                Ok(batch) => batch,
                Err(error) => {
                    log::warn!(
                        "Unable to decode local map cache {}: {error}",
                        candidate.display()
                    );
                    return Some((loaded, false, false));
                }
            };
            if batch.version != CACHE_VERSION || !valid_integrity(&batch) {
                log::warn!(
                    "Rejecting invalid local map cache {} version={} records={}",
                    candidate.display(),
                    batch.version,
                    batch.record_count
                );
                return Some((loaded, false, false));
            }
            loaded.records += 1;
            for uid in batch.removed_ids {
                loaded.entries.remove(&uid);
            }
            for object in batch.upserts {
                if let Some(info) = decode_object(object) {
                    loaded.entries.insert(info.object_id.clone(), info);
                }
            }
            for server_id in batch.removed_replay_checkpoint_ids {
                loaded.replay_checkpoints.remove(&server_id);
            }
            for checkpoint in batch.replay_checkpoints {
                if !checkpoint.server_id.is_empty() && !checkpoint.replay_cache.is_empty() {
                    loaded
                        .replay_checkpoints
                        .insert(checkpoint.server_id, checkpoint.replay_cache);
                }
            }
        }
    };
    let primary_unreadable = path.exists();
    let primary_has_unsupported_envelope = match read(path) {
        Some((cache, true, _)) => {
            return CacheLoad {
                cache,
                replace_file: false,
            };
        }
        Some((_, false, unsupported_envelope)) => unsupported_envelope,
        None => false,
    };
    if primary_has_unsupported_envelope {
        log::warn!(
            "Local map cache uses an unsupported protection version; discarding this cache generation without loading its backup"
        );
        return CacheLoad {
            cache: LoadedCache::default(),
            replace_file: true,
        };
    }

    if primary_unreadable {
        log::warn!(
            "Primary local map cache is unreadable or incompatible; attempting backup {}",
            backup.display()
        );
    }

    let backup_unreadable = backup.exists();
    let backup_has_unsupported_envelope = match read(&backup) {
        Some((cache, true, false)) => {
            return CacheLoad {
                cache,
                replace_file: true,
            };
        }
        Some((_, _, unsupported_envelope)) => unsupported_envelope,
        None => false,
    };
    if backup_has_unsupported_envelope {
        log::warn!(
            "Local map cache backup uses an unsupported protection version; discarding this cache generation"
        );
    }
    let replace_file = primary_unreadable || backup_unreadable;
    if replace_file {
        log::warn!(
            "Local map cache and backup are unreadable or incompatible; starting with an empty cache and rebuilding the disk journal"
        );
    }
    CacheLoad {
        cache: LoadedCache::default(),
        replace_file,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CACHE_VERSION, LocalMapBatch, LocalMapStore, MapObjectInfo, decode_object, encode_object,
        valid_integrity, with_integrity,
    };
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    use super::{COMPACT_MAX_RECORDS, PersistedCache, append_record, compact, load_records};
    use crate::felrax_message::{Dot, Feature, Point, feature};

    #[test]
    fn local_object_round_trip_preserves_internal_feature_metadata() {
        let info = MapObjectInfo::feature(
            Feature {
                uid: "local-feature".to_owned(),
                pos: Some(Point {
                    lat: 59.4,
                    lon: 24.7,
                }),
                geom: Some(feature::Geom::Dot(Dot {})),
                ..Default::default()
            },
            10,
            "self".to_owned(),
            vec![42],
            true,
            321,
        );
        let decoded = decode_object(encode_object(&info).unwrap()).unwrap();
        assert_eq!(decoded.object_id, info.object_id);
        assert_eq!(decoded.groups, vec![42]);
        assert!(decoded.internal);
        assert_eq!(decoded.encoded_size, 321);
    }

    #[test]
    fn clearing_store_removes_every_cached_object() {
        let store = LocalMapStore::open(None, true);
        for uid in ["one", "two"] {
            store.upsert(MapObjectInfo::feature(
                Feature {
                    uid: uid.to_owned(),
                    pos: Some(Point {
                        lat: 59.4,
                        lon: 24.7,
                    }),
                    geom: Some(feature::Geom::Dot(Dot {})),
                    ..Default::default()
                },
                10,
                "self".to_owned(),
                vec![42],
                true,
                321,
            ));
        }

        assert_eq!(store.clear(), 2);
        assert!(store.objects().is_empty());
    }

    #[test]
    fn cache_integrity_rejects_modified_records() {
        let mut batch = with_integrity(LocalMapBatch {
            version: CACHE_VERSION,
            upserts: Vec::new(),
            removed_ids: vec!["removed".to_owned()],
            checksum: Vec::new(),
            record_count: 0,
            replay_checkpoints: Vec::new(),
            removed_replay_checkpoint_ids: Vec::new(),
        });
        assert!(valid_integrity(&batch));
        batch.removed_ids[0] = "tampered".to_owned();
        assert!(!valid_integrity(&batch));
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    #[test]
    fn a_long_journal_is_counted_and_compacts_to_one_record() {
        let directory =
            std::env::temp_dir().join(format!("felrax-journal-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("map-objects.encfx");
        for index in 0..=COMPACT_MAX_RECORDS {
            let batch = with_integrity(LocalMapBatch {
                version: CACHE_VERSION,
                upserts: Vec::new(),
                removed_ids: vec![format!("removed-{index}")],
                checksum: Vec::new(),
                record_count: 0,
                replay_checkpoints: Vec::new(),
                removed_replay_checkpoint_ids: Vec::new(),
            });
            append_record(&path, &batch).unwrap();
        }
        let loaded = load_records(&path);
        assert_eq!(loaded.cache.records, COMPACT_MAX_RECORDS + 1);

        compact(
            &path,
            PersistedCache {
                entries: Vec::new(),
                replay_checkpoints: Vec::new(),
            },
        )
        .unwrap();
        assert_eq!(load_records(&path).cache.records, 1);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
