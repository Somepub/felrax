//! Background restore and protected append-only journal for map objects and replay checkpoints.
//! Disk restoration merges beneath newer in-memory changes. Writer flushes drain
//! dirty IDs under the state lock, perform protection/I/O outside it, and requeue
//! changes on append failure. This local format is never a group wire message.

#[cfg(not(target_arch = "wasm32"))]
mod record;
mod store;

pub(crate) use store::LocalMapStore;
use store::pending_count;

use super::persistence_metrics::CacheMetrics;
use crate::map::MapObjectInfo;
use parking_lot::RwLock;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[cfg(not(target_arch = "wasm32"))]
use crate::felrax_message::{LocalMapObject, LocalReplayCheckpoint};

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

#[cfg(target_arch = "wasm32")]
const WEB_RECORD_ID: &str = "felrax.map-objects";
#[cfg(target_arch = "wasm32")]
const WEB_FLUSH_DELAY: std::time::Duration = std::time::Duration::from_millis(750);

#[cfg(not(target_arch = "wasm32"))]
const COMPACT_MIN_BYTES: u64 = 64 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const COMPACT_MAX_RECORDS: u64 = 64;
#[cfg(not(target_arch = "wasm32"))]
const MAX_RECORD_BYTES: usize = 256 * 1024 * 1024;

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

#[cfg(test)]
mod tests {
    use super::super::persistence_codec::{
        CACHE_VERSION, decode_object, encode_object, valid_integrity, with_integrity,
    };
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    use super::record::{append_record, compact, load_records};
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    use super::{COMPACT_MAX_RECORDS, PersistedCache};
    use super::{LocalMapStore, MapObjectInfo};
    use crate::felrax_message::LocalMapBatch;
    use crate::felrax_message::{Dot, Feature, Point, feature};

    #[test]
    fn geochat_share_survives_edits_and_reload_without_creating_a_route() {
        let mut store = crate::map::MapObjectInfoStore::default();
        let info = MapObjectInfo::feature(
            Feature {
                uid: "local".into(),
                ..Default::default()
            },
            10,
            "self".into(),
            vec![],
            true,
            10,
        );
        let room = crate::tak::tak_server_group_chat_id("server", "Team");
        assert!(!info.has_delivery_history());
        store.upsert(info.clone());
        assert!(store.record_geochat_share("local", room.clone()));
        assert!(!store.record_geochat_share("local", room.clone()));
        store.upsert(info);
        let decoded = decode_object(encode_object(store.get("local").unwrap()).unwrap()).unwrap();
        assert!(decoded.has_delivery_history());
        assert_eq!(decoded.geochat_room_ids, [room]);
        assert!(decoded.tak_server_ids.is_empty() && decoded.tak_destinations.is_empty());
    }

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
