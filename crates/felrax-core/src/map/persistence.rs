use crate::{
    felrax_message::{LocalMapBatch, LocalMapObject, local_map_object},
    group::{decode_group_id, encode_group_id},
    map::{MapObjectInfo, MapObjectPayload},
    text,
};
use parking_lot::RwLock;
use prost::Message as _;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
use crate::platform::secure_storage;
#[cfg(target_arch = "wasm32")]
use crate::profile::web_store;

const CACHE_VERSION: u32 = 1;
#[cfg(target_arch = "wasm32")]
const WEB_RECORD_ID: &str = "felrax.map-objects";
#[cfg(target_arch = "wasm32")]
const WEB_FLUSH_DELAY: Duration = Duration::from_millis(750);
#[cfg(not(target_arch = "wasm32"))]
const COMPACT_MIN_BYTES: u64 = 64 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const MAX_RECORD_BYTES: usize = 256 * 1024 * 1024;

#[derive(Default)]
struct CacheState {
    entries: HashMap<String, MapObjectInfo>,
    dirty: HashSet<String>,
    removed: HashSet<String>,
    replace_file: bool,
}

#[derive(Default)]
struct CacheMetrics {
    pending: AtomicUsize,
    last_flush_ms: AtomicU64,
}

#[derive(Clone, Copy, Default)]
pub struct LocalPersistenceSnapshot {
    pub pending: usize,
    pub last_flush_ms: u64,
}

pub struct LocalMapStore {
    state: Arc<RwLock<CacheState>>,
    metrics: Arc<CacheMetrics>,
    wake: crossbeam_channel::Sender<()>,
    restore: crossbeam_channel::Receiver<Vec<MapObjectInfo>>,
    #[cfg(target_arch = "wasm32")]
    persistent: bool,
    #[cfg(target_arch = "wasm32")]
    dirty_since: parking_lot::Mutex<Option<web_time::Instant>>,
}

impl LocalMapStore {
    pub fn open(directory: Option<PathBuf>, persistent: bool) -> Self {
        let state = Arc::new(RwLock::new(CacheState::default()));
        let metrics = Arc::new(CacheMetrics::default());
        let (wake, receiver) = crossbeam_channel::bounded(1);
        let (restore_sender, restore) = crossbeam_channel::bounded(1);

        #[cfg(not(target_arch = "wasm32"))]
        if let Some(directory) = directory {
            let path = directory.join("map-objects.encfx");
            log::debug!(
                "Local map cache loading in background path={}",
                path.display()
            );
            spawn_loader_and_writer(
                path,
                state.clone(),
                metrics.clone(),
                receiver,
                restore_sender,
            );
            return Self::from_parts(state, metrics, wake, restore, persistent);
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = directory;
            drop(receiver);
            if persistent {
                spawn_web_loader(state.clone(), restore_sender);
            } else {
                drop(restore_sender);
            }
            Self::from_parts(state, metrics, wake, restore, persistent)
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            drop(receiver);
            drop(restore_sender);
            Self::from_parts(state, metrics, wake, restore, persistent)
        }
    }

    fn from_parts(
        state: Arc<RwLock<CacheState>>,
        metrics: Arc<CacheMetrics>,
        wake: crossbeam_channel::Sender<()>,
        restore: crossbeam_channel::Receiver<Vec<MapObjectInfo>>,
        persistent: bool,
    ) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let _ = persistent;
        Self {
            state,
            metrics,
            wake,
            restore,
            #[cfg(target_arch = "wasm32")]
            persistent,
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
            state.replace_file || !state.dirty.is_empty() || !state.removed.is_empty()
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
            state
                .entries
                .values()
                .filter_map(encode_object)
                .collect::<Vec<_>>()
        };

        let batch = with_integrity(LocalMapBatch {
            version: CACHE_VERSION,
            upserts,
            removed_ids: Vec::new(),
            checksum: Vec::new(),
            record_count: 0,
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

    pub fn take_restored_objects(&self) -> Option<Vec<MapObjectInfo>> {
        self.restore.try_recv().ok()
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
        self.metrics.pending.store(
            state.dirty.len() + state.removed.len() + usize::from(state.replace_file),
            Ordering::Relaxed,
        );
    }
}

#[cfg(target_arch = "wasm32")]
fn spawn_web_loader(
    state: Arc<RwLock<CacheState>>,
    restore: crossbeam_channel::Sender<Vec<MapObjectInfo>>,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let started = web_time::Instant::now();
        let loaded = match web_store::load(WEB_RECORD_ID).await {
            Some(bytes) => decode_batch(&bytes),
            None => HashMap::new(),
        };

        let mut restored = Vec::with_capacity(loaded.len());
        {
            let mut state = state.write();
            if !state.replace_file {
                for (uid, info) in loaded {
                    if !state.entries.contains_key(&uid) && !state.removed.contains(&uid) {
                        state.entries.insert(uid, info.clone());
                        restored.push(info);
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
    });
}

#[cfg(target_arch = "wasm32")]
fn decode_batch(bytes: &[u8]) -> HashMap<String, MapObjectInfo> {
    let mut entries = HashMap::new();
    let batch = match LocalMapBatch::decode(bytes) {
        Ok(batch) => batch,
        Err(error) => {
            log::warn!("Unable to read local map cache: {error}");
            return entries;
        }
    };
    if batch.version != CACHE_VERSION || !valid_integrity(&batch) {
        log::info!(
            "discarding local map cache version={} expected={CACHE_VERSION}",
            batch.version
        );
        return entries;
    }
    for uid in batch.removed_ids {
        entries.remove(&uid);
    }
    for object in batch.upserts {
        if let Some(info) = decode_object(object) {
            entries.insert(info.object_id.clone(), info);
        }
    }
    entries
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_loader_and_writer(
    path: PathBuf,
    state: Arc<RwLock<CacheState>>,
    metrics: Arc<CacheMetrics>,
    receiver: crossbeam_channel::Receiver<()>,
    restore: crossbeam_channel::Sender<Vec<MapObjectInfo>>,
) {
    let _ = std::thread::Builder::new()
        .name("felrax-map-cache".to_owned())
        .spawn(move || {
            let started = web_time::Instant::now();
            let loaded = load_records(&path);
            let mut restored = Vec::with_capacity(loaded.len());
            {
                let mut state = state.write();
                if !state.replace_file {
                    for (uid, info) in loaded {
                        if !state.entries.contains_key(&uid) && !state.removed.contains(&uid) {
                            state.entries.insert(uid, info.clone());
                            restored.push(info);
                        }
                    }
                }
            }

            if should_compact(&path, &state) {
                let current = state
                    .read()
                    .entries
                    .values()
                    .filter_map(encode_object)
                    .collect();
                if let Err(error) = compact(&path, current) {
                    log::warn!("Unable to compact local map cache after loading: {error}");
                }
            }

            log::debug!(
                "Local map cache ready objects={} elapsed_ms={} path={}",
                restored.len(),
                started.elapsed().as_millis(),
                path.display()
            );
            let _ = restore.send(restored);

            while receiver.recv().is_ok() {
                while receiver.recv_timeout(Duration::from_millis(150)).is_ok() {}
                if let Err(error) = flush_changes(&path, &state, &metrics) {
                    log::warn!("Unable to persist local map objects: {error}");
                }
            }
            let _ = flush_changes(&path, &state, &metrics);
        });
}

#[cfg(not(target_arch = "wasm32"))]
fn should_compact(path: &Path, state: &RwLock<CacheState>) -> bool {
    let length = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let estimated_current = state
        .read()
        .entries
        .values()
        .filter_map(encode_object)
        .map(|object| object.encoded_len())
        .sum::<usize>() as u64;
    length > COMPACT_MIN_BYTES.max(estimated_current.saturating_mul(3))
}

#[cfg(not(target_arch = "wasm32"))]
fn flush_changes(
    path: &Path,
    state: &RwLock<CacheState>,
    metrics: &CacheMetrics,
) -> Result<(), String> {
    let started = web_time::Instant::now();
    let (replace_file, batch, current) = {
        let mut state = state.write();
        if !state.replace_file && state.dirty.is_empty() && state.removed.is_empty() {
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
        let current = state
            .entries
            .values()
            .filter_map(encode_object)
            .collect::<Vec<_>>();
        (
            replace_file,
            with_integrity(LocalMapBatch {
                version: CACHE_VERSION,
                upserts,
                removed_ids,
                checksum: Vec::new(),
                record_count: 0,
            }),
            current,
        )
    };

    if replace_file {
        if let Err(error) = compact(path, current) {
            state.write().replace_file = true;
            return Err(error);
        }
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
        let mut state = state.write();
        for object in &batch.upserts {
            state.dirty.insert(object.object_id.clone());
        }
        for uid in &batch.removed_ids {
            state.removed.insert(uid.clone());
        }
        return Err(error);
    }

    let length = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let estimated_current = current
        .iter()
        .map(LocalMapObject::encoded_len)
        .sum::<usize>() as u64;
    if length > COMPACT_MIN_BYTES.max(estimated_current.saturating_mul(3)) {
        compact(path, current)?;
    }
    metrics.pending.store(
        state.read().dirty.len()
            + state.read().removed.len()
            + usize::from(state.read().replace_file),
        Ordering::Relaxed,
    );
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
fn compact(path: &Path, current: Vec<LocalMapObject>) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    let backup = path.with_extension("bak");
    let batch = with_integrity(LocalMapBatch {
        version: CACHE_VERSION,
        upserts: current,
        removed_ids: Vec::new(),
        checksum: Vec::new(),
        record_count: 0,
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
    // Keep the previous compacted generation as a recovery copy.
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn load_records(path: &Path) -> HashMap<String, MapObjectInfo> {
    use std::io::Read as _;
    let backup = path.with_extension("bak");
    let read = |candidate: &Path| -> Option<HashMap<String, MapObjectInfo>> {
        let mut file = std::fs::File::open(candidate).ok()?;
        let mut entries = HashMap::new();
        loop {
            let mut length = [0_u8; 4];
            match file.read_exact(&mut length) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Some(entries);
                }
                Err(error) => {
                    log::warn!(
                        "Unable to read local map cache {}: {error}",
                        candidate.display()
                    );
                    return None;
                }
            }
            let length = u32::from_le_bytes(length) as usize;
            if length == 0 || length > MAX_RECORD_BYTES {
                log::warn!("Rejecting corrupt local map cache record length {length}");
                return None;
            }
            let mut protected = vec![0_u8; length];
            if file.read_exact(&mut protected).is_err() {
                log::warn!("Rejecting truncated local map cache record");
                return None;
            }
            let batch = secure_storage::unprotect(&protected)
                .ok()
                .and_then(|bytes| LocalMapBatch::decode(bytes.as_slice()).ok())
                .filter(|batch| batch.version == CACHE_VERSION && valid_integrity(batch))?;
            for uid in batch.removed_ids {
                entries.remove(&uid);
            }
            for object in batch.upserts {
                if let Some(info) = decode_object(object) {
                    entries.insert(info.object_id.clone(), info);
                }
            }
        }
    };
    if let Some(entries) = read(path) {
        return entries;
    }
    if path.exists() {
        log::warn!(
            "Primary local map cache rejected; attempting backup {}",
            backup.display()
        );
    }
    read(&backup).unwrap_or_default()
}

fn with_integrity(mut batch: LocalMapBatch) -> LocalMapBatch {
    batch.record_count = (batch.upserts.len() + batch.removed_ids.len()) as u32;
    batch.checksum = batch_checksum(&batch);
    batch
}

fn valid_integrity(batch: &LocalMapBatch) -> bool {
    batch.record_count as usize == batch.upserts.len() + batch.removed_ids.len()
        && batch.checksum == batch_checksum(batch)
}

fn batch_checksum(batch: &LocalMapBatch) -> Vec<u8> {
    let canonical = LocalMapBatch {
        version: batch.version,
        upserts: batch.upserts.clone(),
        removed_ids: batch.removed_ids.clone(),
        checksum: Vec::new(),
        record_count: batch.record_count,
    };
    let mut bytes = Vec::with_capacity(canonical.encoded_len());
    canonical
        .encode(&mut bytes)
        .expect("protobuf encoding cannot fail");
    Sha256::digest(bytes).to_vec()
}

fn encode_object(info: &MapObjectInfo) -> Option<LocalMapObject> {
    let payload = match &info.payload {
        MapObjectPayload::Feature(feature) => local_map_object::Payload::Feature(feature.clone()),
        MapObjectPayload::Pli(pli) => local_map_object::Payload::Pli(pli.clone()),
        MapObjectPayload::SelfMarker(_) => return None,
    };
    Some(LocalMapObject {
        object_id: info.object_id.clone(),
        created_at: info.created_at,
        updated_at: info.updated_at,
        sender_uid: info.sender_uid.clone(),
        group_id: info.groups.iter().map(|id| encode_group_id(*id)).collect(),
        internal: info.internal,
        encoded_size: info.encoded_size as u64,
        owner_plugin_id: info.owner_plugin_id.clone().unwrap_or_default(),
        plugin_persistent: info.plugin_persistent,
        payload: Some(payload),
    })
}

fn decode_object(object: LocalMapObject) -> Option<MapObjectInfo> {
    let groups = object
        .group_id
        .iter()
        .filter_map(|id| decode_group_id(id))
        .collect();
    let payload = match object.payload? {
        local_map_object::Payload::Feature(mut feature) => {
            text::normalize_feature_text(&mut feature);
            MapObjectPayload::Feature(feature)
        }
        local_map_object::Payload::Pli(pli) => MapObjectPayload::Pli(pli),
    };
    Some(MapObjectInfo {
        object_id: object.object_id,
        created_at: object.created_at,
        updated_at: object.updated_at,
        received_at: None,
        sender_uid: object.sender_uid,
        groups,
        internal: object.internal,
        encoded_size: object.encoded_size as usize,
        owner_plugin_id: (!object.owner_plugin_id.is_empty()).then_some(object.owner_plugin_id),
        plugin_persistent: object.plugin_persistent,
        payload,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
        });
        assert!(valid_integrity(&batch));
        batch.removed_ids[0] = "tampered".to_owned();
        assert!(!valid_integrity(&batch));
    }
}
