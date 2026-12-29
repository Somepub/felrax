use super::{BaseTile, MAX_TILE_PAYLOAD_BYTES};
use bytes::Bytes;
use galileo::layer::data_provider::PersistentCacheController;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct TileCacheStats {
    pub files: u64,
    pub bytes: u64,
}

pub(in crate::map) struct BoundedTileCache {
    root: PathBuf,
    budget_root: PathBuf,
    max_bytes: Option<u64>,
    max_age: std::time::Duration,
    trim_running: Arc<AtomicBool>,
    access_times: Arc<parking_lot::Mutex<HashMap<PathBuf, SystemTime>>>,
}

impl BoundedTileCache {
    pub(in crate::map) fn new(
        root: &Path,
        max_bytes: Option<u64>,
        max_age: std::time::Duration,
    ) -> Result<Self, galileo::error::GalileoError> {
        fs::create_dir_all(root).map_err(|error| {
            galileo::error::GalileoError::FsIo(format!(
                "failed to initialize tile cache folder {:?}: {error}",
                root
            ))
        })?;
        let cache = Self {
            root: root.to_path_buf(),
            budget_root: root.to_path_buf(),
            max_bytes,
            max_age,
            trim_running: Arc::new(AtomicBool::new(false)),
            access_times: Arc::new(parking_lot::Mutex::new(HashMap::new())),
        };
        cache.schedule_trim();
        Ok(cache)
    }

    pub(super) fn namespace(mut self, namespace: &str) -> Self {
        self.root = self.root.join(namespace);
        self
    }

    fn path_for(&self, key: &str) -> PathBuf {
        let stripped = key
            .strip_prefix("http://")
            .or_else(|| key.strip_prefix("https://"))
            .unwrap_or(key);
        if self
            .root
            .parent()
            .is_some_and(|parent| parent.ends_with("custom"))
        {
            use std::hash::{Hash, Hasher};
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut hash);
            self.root.join(format!("{:016x}.tile", hash.finish()))
        } else {
            self.root.join(Path::new(stripped))
        }
    }

    pub(in crate::map) fn get_stale(&self, key: &str) -> Option<Bytes> {
        let path = self.path_for(key);
        if fs::metadata(&path).ok()?.len() > MAX_TILE_PAYLOAD_BYTES as u64 {
            self.remove(key);
            return None;
        }
        let bytes = fs::read(&path).ok()?;
        if self.max_bytes.is_some() {
            self.access_times.lock().insert(path, SystemTime::now());
        }
        Some(bytes.into())
    }

    fn schedule_trim(&self) {
        let Some(max_bytes) = self.max_bytes else {
            return;
        };
        if self
            .trim_running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let root = self.budget_root.clone();
        let trim_running = self.trim_running.clone();
        let access_times = self.access_times.clone();
        std::thread::spawn(move || {
            trim_cache_directory(&root, max_bytes, &access_times);
            trim_running.store(false, Ordering::Release);
        });
    }
}

impl PersistentCacheController<str, Bytes> for BoundedTileCache {
    fn get(&self, key: &str) -> Option<Bytes> {
        let path = self.path_for(key);
        let modified = fs::metadata(&path).ok()?.modified().ok()?;
        if modified.elapsed().ok()? >= self.max_age {
            return None;
        }
        self.get_stale(key)
    }

    fn insert(&self, key: &str, data: &Bytes) -> Result<(), galileo::error::GalileoError> {
        let path = self.path_for(key);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if data.len() > MAX_TILE_PAYLOAD_BYTES {
            return Err(galileo::error::GalileoError::Generic(
                "tile response exceeds size limit".into(),
            ));
        }
        let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let result = fs::write(&temporary, data).and_then(|()| fs::rename(&temporary, &path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
        if self.max_bytes.is_some() {
            self.access_times.lock().insert(path, SystemTime::now());
        }
        self.schedule_trim();
        Ok(())
    }

    fn remove(&self, key: &str) {
        let path = self.path_for(key);
        let _ = fs::remove_file(&path);
        self.access_times.lock().remove(&path);
    }
}

fn trim_cache_directory(
    root: &Path,
    max_bytes: u64,
    access_times: &parking_lot::Mutex<HashMap<PathBuf, SystemTime>>,
) {
    let mut entries = Vec::new();
    collect_cache_files(root, &mut entries);
    let mut total = entries.iter().map(|(_, size, _)| *size).sum::<u64>();
    if total <= max_bytes {
        return;
    }
    let access_snapshot = access_times.lock().clone();
    entries
        .sort_by_key(|(path, _, modified)| access_snapshot.get(path).copied().unwrap_or(*modified));
    let mut evicted = Vec::new();
    for (path, size, _) in entries {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
            evicted.push(path);
        }
    }
    let mut access_times = access_times.lock();
    for path in evicted {
        access_times.remove(&path);
    }
}

fn collect_cache_files(root: &Path, entries: &mut Vec<(PathBuf, u64, SystemTime)>) {
    let Ok(read_dir) = fs::read_dir(root) else {
        return;
    };
    for entry in read_dir.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            collect_cache_files(&path, entries);
        } else if file_type.is_file()
            && let Ok(metadata) = entry.metadata()
        {
            entries.push((
                path,
                metadata.len(),
                metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            ));
        }
    }
}

pub fn tile_cache_stats(root: &Path) -> TileCacheStats {
    let mut entries = Vec::new();
    collect_cache_files(root, &mut entries);
    TileCacheStats {
        files: entries.len() as u64,
        bytes: entries.iter().map(|(_, size, _)| *size).sum(),
    }
}

pub fn tile_cache_stats_for_tile(root: &Path, tile: BaseTile) -> TileCacheStats {
    let prefixes = if let BaseTile::Custom(id) | BaseTile::CustomOverlay(id) = tile {
        vec![format!("custom/{id}")]
    } else if tile == BaseTile::NasaGibsHybrid {
        vec![
            tile_cache_prefix(tile),
            tile_cache_prefix(BaseTile::OpenFreeMap),
        ]
    } else {
        vec![tile_cache_prefix(tile)]
    };
    let mut entries = Vec::new();
    collect_cache_files(root, &mut entries);
    entries.retain(|(path, _, _)| {
        let relative = path
            .strip_prefix(root)
            .ok()
            .map(|value| value.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        prefixes.iter().any(|prefix| {
            let prefix = prefix.trim_end_matches('/');
            relative == prefix
                || relative
                    .strip_prefix(prefix)
                    .is_some_and(|suffix| suffix.starts_with('/'))
        })
    });
    TileCacheStats {
        files: entries.len() as u64,
        bytes: entries.iter().map(|(_, size, _)| *size).sum(),
    }
}

fn tile_cache_prefix(tile: BaseTile) -> String {
    if matches!(tile, BaseTile::NasaGibsTrueColor | BaseTile::NasaGibsHybrid) {
        return "gibs.earthdata.nasa.gov/wmts/epsg3857/best/MODIS_Terra_CorrectedReflectance_TrueColor".to_owned();
    }
    let url = tile.tile_url(0, 0, 0);
    let stripped = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(&url);
    let path = stripped.split('?').next().unwrap_or(stripped);
    if let Some(index) = path.find("/0/0/0") {
        return path[..index].to_owned();
    }
    path.to_owned()
}

#[cfg(test)]
mod tests {
    use super::{
        BaseTile, BoundedTileCache, Bytes, MAX_TILE_PAYLOAD_BYTES, PersistentCacheController, fs,
    };

    #[test]
    fn tile_cache_expires_without_losing_offline_copy() {
        let root = temp_path("cache");
        let mut cache =
            BoundedTileCache::new(&root, None, std::time::Duration::from_secs(60)).unwrap();
        let url = BaseTile::OpenFreeMap.tile_url(0, 0, 0);
        let bytes = Bytes::from_static(b"cached tile");
        cache.insert(&url, &bytes).unwrap();
        assert_eq!(cache.get(&url), Some(bytes.clone()));
        cache.max_age = std::time::Duration::ZERO;
        assert_eq!(cache.get(&url), None);
        assert_eq!(cache.get_stale(&url), Some(bytes.clone()));
        cache.max_age = std::time::Duration::from_secs(60);
        cache.insert(&url, &bytes).unwrap();
        assert_eq!(cache.get(&url), Some(bytes));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tile_cache_rejects_oversized_entries() {
        let root = temp_path("cache");
        let cache = BoundedTileCache::new(&root, None, BaseTile::Osm.refresh_interval()).unwrap();
        let bytes = Bytes::from(vec![0; MAX_TILE_PAYLOAD_BYTES + 1]);
        assert!(cache.insert("https://example.org/0/0/0", &bytes).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    fn temp_path(extension: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("felrax-{}.{}", uuid::Uuid::new_v4(), extension))
    }
}
