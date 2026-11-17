//! Tiles handling for map rendering.

mod session;
pub use session::{
    ActiveTileSelection, apply_tile_cache_limit, restore_active_tile, select_local_tile,
    select_online_tile,
};

#[cfg(target_os = "android")]
use crate::platform::invite_io::{read_xyz_tile, read_xyz_tile_metadata};
#[cfg(target_arch = "wasm32")]
use crate::platform::web_store::load;

pub use crate::profile::{LocalTileFormat, LocalTileSource};
use crate::profile::{OnlineMapSource, TileCacheLimit};
use bytes::Bytes;
use galileo::Color;
use galileo::Messenger;
use galileo::error::GalileoError;
use galileo::layer::RasterTileLayer;
#[cfg(not(target_arch = "wasm32"))]
use galileo::layer::data_provider::PersistentCacheController;
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;
use galileo::layer::raster_tile_layer::RasterTileLoader;
use galileo::layer::vector_tile_layer::VectorTileLayer;
use galileo::layer::vector_tile_layer::VectorTileLayerBuilder;
use galileo::layer::vector_tile_layer::style::{
    StyleRule, VectorTileLabelSymbol, VectorTileLineSymbol, VectorTilePolygonSymbol,
    VectorTileStyle, VectorTileSymbol, VtTextStyle,
};
use galileo::platform::PlatformService;
use galileo::render::text::{FontStyle, FontWeight, HorizontalAlignment, VerticalAlignment};
use galileo::tile_schema::TileIndex;
use galileo::tile_schema::TileSchemaBuilder;
use serde::{Deserialize, Serialize};
use std::fmt;
#[cfg(target_arch = "wasm32")]
use std::io::Read;
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    collections::HashMap,
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::SystemTime,
};

const MAX_TILE_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_BROWSER_MBTILES_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_BROWSER_PMTILES_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserTileArchiveDescriptor {
    pub id: String,
    pub name: String,
    pub size_bytes: u64,
    pub chunked: bool,
    pub tile_type: Option<u8>,
    pub compression: Option<u8>,
    pub min_zoom: Option<u8>,
    pub max_zoom: Option<u8>,
}

impl BrowserTileArchiveDescriptor {
    pub fn mbtiles(id: String, name: String, size_bytes: u64) -> Self {
        Self {
            id,
            name,
            size_bytes,
            chunked: false,
            tile_type: None,
            compression: None,
            min_zoom: None,
            max_zoom: None,
        }
    }

    pub fn pmtiles(id: String, name: String, size_bytes: u64, header: &pmtiles2::Header) -> Self {
        Self {
            id,
            name,
            size_bytes,
            chunked: true,
            tile_type: Some(header.tile_type as u8),
            compression: Some(header.tile_compression as u8),
            min_zoom: Some(header.min_zoom),
            max_zoom: Some(header.max_zoom),
        }
    }

    pub fn parse(path: &str) -> Result<Option<Self>, String> {
        let Some(rest) = path.strip_prefix("felrax-idb://") else {
            return Ok(None);
        };
        let (identity, query) = rest
            .split_once('?')
            .ok_or_else(|| "Browser tile archive metadata is incomplete.".to_owned())?;
        let (id, encoded_name) = identity
            .split_once('/')
            .ok_or_else(|| "Browser tile archive identity is incomplete.".to_owned())?;
        if id.is_empty() {
            return Err("Browser tile archive ID is empty.".to_owned());
        }
        let name_bytes = base64::Engine::decode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            encoded_name,
        )
        .map_err(|_| "Browser tile archive name is invalid.".to_owned())?;
        let name = String::from_utf8(name_bytes)
            .map_err(|_| "Browser tile archive name is not valid UTF-8.".to_owned())?;
        let values = query
            .split('&')
            .filter_map(|part| part.split_once('='))
            .collect::<std::collections::HashMap<_, _>>();
        let read_u64 = |key: &str| {
            values
                .get(key)
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or_else(|| format!("Browser tile archive metadata is missing {key}."))
        };
        let size_bytes = read_u64("size")?;
        let chunked = match values.get("storage") {
            None => false,
            Some(&"chunks") => true,
            Some(_) => return Err("Browser tile archive storage type is unknown.".to_owned()),
        };
        let max_size = if chunked {
            MAX_BROWSER_PMTILES_BYTES
        } else {
            MAX_BROWSER_MBTILES_BYTES
        };
        if size_bytes == 0 || size_bytes > max_size {
            return Err("Browser tile archive size is outside the supported limit.".to_owned());
        }
        let (tile_type, compression, min_zoom, max_zoom) = if chunked {
            let as_u8 = |key: &str| {
                read_u64(key)?
                    .try_into()
                    .map_err(|_| format!("Browser tile archive {key} is invalid."))
            };
            (
                Some(as_u8("tile_type")?),
                Some(as_u8("compression")?),
                Some(as_u8("min_zoom")?),
                Some(as_u8("max_zoom")?),
            )
        } else {
            (None, None, None, None)
        };
        if let (Some(min_zoom), Some(max_zoom)) = (min_zoom, max_zoom)
            && (min_zoom > max_zoom || max_zoom > 30)
        {
            return Err("Browser PMTiles zoom range is invalid.".to_owned());
        }
        Ok(Some(Self {
            id: id.to_owned(),
            name,
            size_bytes,
            chunked,
            tile_type,
            compression,
            min_zoom,
            max_zoom,
        }))
    }

    pub fn to_path(&self) -> String {
        let encoded_name = base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            self.name.as_bytes(),
        );
        let metadata = if self.chunked {
            format!(
                "size={}&storage=chunks&tile_type={}&compression={}&min_zoom={}&max_zoom={}",
                self.size_bytes,
                self.tile_type.unwrap_or_default(),
                self.compression.unwrap_or_default(),
                self.min_zoom.unwrap_or_default(),
                self.max_zoom.unwrap_or_default(),
            )
        } else {
            format!("size={}", self.size_bytes)
        };
        format!("felrax-idb://{}/{encoded_name}?{metadata}", self.id)
    }

    pub fn record_key(&self) -> String {
        format!("felrax-local-tiles:{}", self.id)
    }

    pub fn size_mb(&self) -> u64 {
        self.size_bytes.div_ceil(1024 * 1024)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn local_tile_reader_count() -> usize {
    std::thread::available_parallelism()
        .map(|count| count.get().min(4))
        .unwrap_or(1)
        .max(1)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum BaseTile {
    #[default]
    Osm,
    NasaGibsTrueColor,
    NasaGibsHybrid,
    OpenFreeMap,
    Custom(uuid::Uuid),
    CustomOverlay(uuid::Uuid),
}

impl BaseTile {
    pub fn preference_key(self) -> String {
        match self {
            Self::Custom(id) => format!("custom:{id}"),
            Self::CustomOverlay(id) => format!("overlay:{id}"),
            _ => serde_json::to_value(self)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default(),
        }
    }

    pub fn from_preference_key(key: &str) -> Option<Self> {
        if let Some(id) = key.strip_prefix("custom:") {
            return id.parse().ok().map(Self::Custom);
        }
        if let Some(id) = key.strip_prefix("overlay:") {
            return id.parse().ok().map(Self::CustomOverlay);
        }
        serde_json::from_value(serde_json::Value::String(key.to_owned())).ok()
    }

    pub fn layer_count(self) -> usize {
        if matches!(self, BaseTile::NasaGibsHybrid | BaseTile::CustomOverlay(_)) {
            2
        } else {
            1
        }
    }

    pub fn refresh_interval(self) -> std::time::Duration {
        std::time::Duration::from_secs(match self {
            Self::Osm => 7 * 24 * 60 * 60,
            Self::OpenFreeMap | Self::Custom(_) | Self::CustomOverlay(_) => 24 * 60 * 60,
            Self::NasaGibsTrueColor | Self::NasaGibsHybrid => 6 * 60 * 60,
        })
    }

    pub fn refresh_interval_for(self, custom: Option<&OnlineMapSource>) -> std::time::Duration {
        custom.map_or_else(
            || self.refresh_interval(),
            |source| std::time::Duration::from_secs(source.effective_cache_seconds()),
        )
    }

    fn tile_url(self, z: u8, x: u32, y: u32) -> String {
        match self {
            Self::Osm => format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png"),
            Self::NasaGibsTrueColor | Self::NasaGibsHybrid => {
                let now = web_time::SystemTime::now()
                    .duration_since(web_time::UNIX_EPOCH)
                    .unwrap_or_default();
                let seconds = now.as_secs().saturating_sub(2 * 24 * 60 * 60);
                let date = chrono::DateTime::from_timestamp(seconds.min(i64::MAX as u64) as i64, 0)
                    .map(|date| date.format("%Y-%m-%d").to_string())
                    .unwrap_or_else(|| "default".to_owned());
                format!(
                    "https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/MODIS_Terra_CorrectedReflectance_TrueColor/default/{date}/GoogleMapsCompatible_Level9/{z}/{y}/{x}.jpg"
                )
            }
            Self::Custom(_) | Self::CustomOverlay(_) => String::new(),
            Self::OpenFreeMap => {
                format!("https://tiles.openfreemap.org/planet/latest/{z}/{x}/{y}.pbf")
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod vector_archive;
#[cfg(not(target_arch = "wasm32"))]
use vector_archive::LocalVectorLoader;

#[cfg(target_arch = "wasm32")]
mod browser_archive;

#[cfg(not(target_arch = "wasm32"))]
mod http;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default)]
pub struct TileCacheStats {
    pub files: u64,
    pub bytes: u64,
}

#[cfg(not(target_arch = "wasm32"))]
struct BoundedTileCache {
    root: PathBuf,
    budget_root: PathBuf,
    max_bytes: Option<u64>,
    max_age: std::time::Duration,
    trim_running: Arc<AtomicBool>,
    access_times: Arc<parking_lot::Mutex<HashMap<PathBuf, SystemTime>>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl BoundedTileCache {
    fn new(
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

    fn namespace(mut self, namespace: &str) -> Self {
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

    fn get_stale(&self, key: &str) -> Option<Bytes> {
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

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
pub fn tile_cache_stats(root: &Path) -> TileCacheStats {
    let mut entries = Vec::new();
    collect_cache_files(root, &mut entries);
    TileCacheStats {
        files: entries.len() as u64,
        bytes: entries.iter().map(|(_, size, _)| *size).sum(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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

impl fmt::Display for BaseTile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Osm => "OSM",
            Self::NasaGibsTrueColor => "NASA Satellite",
            Self::NasaGibsHybrid => "NASA Hybrid",
            Self::OpenFreeMap => "OpenFreeMap",
            Self::Custom(_) | Self::CustomOverlay(_) => "Server map",
        })
    }
}

fn build_raster_tile_layer(
    tile: BaseTile,
    messenger: Option<impl Messenger + 'static>,
    tile_cache_dir: Option<&Path>,
    tile_cache_limit: TileCacheLimit,
) -> Result<RasterTileLayer, GalileoError> {
    #[cfg(target_arch = "wasm32")]
    let _ = (tile_cache_dir, tile_cache_limit);

    #[cfg(not(target_arch = "wasm32"))]
    let mut builder = RasterTileLayerBuilder::new_with_loader(http::HttpTileLoader::new(
        tile,
        tile_cache_dir,
        tile_cache_limit,
    )?);
    #[cfg(target_arch = "wasm32")]
    let mut builder = RasterTileLayerBuilder::new_rest(move |index: &TileIndex| {
        tile.tile_url(index.z as u8, index.x as u32, index.y as u32)
    });

    if matches!(tile, BaseTile::NasaGibsTrueColor | BaseTile::NasaGibsHybrid) {
        let tile_schema = TileSchemaBuilder::web_mercator(0..=9)
            .build()
            .map_err(|error| galileo::error::GalileoError::Configuration(error.to_string()))?;
        builder = builder.with_tile_schema(tile_schema);
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        builder = builder.with_image_cache_limit_bytes(decoded_image_cache_limit());
    }

    if let Some(messenger) = messenger {
        builder = builder.with_messenger(messenger);
    }

    let mut layer = builder.build()?;
    layer.set_fade_in_duration(web_time::Duration::ZERO);

    Ok(layer)
}

fn build_openfreemap_layer(
    messenger: Option<impl Messenger + 'static>,
    tile_cache_dir: Option<&Path>,
    tile_cache_limit: TileCacheLimit,
    transparent_background: bool,
) -> Result<VectorTileLayer, GalileoError> {
    #[cfg(target_arch = "wasm32")]
    let _ = (tile_cache_dir, tile_cache_limit);

    let tile_schema = TileSchemaBuilder::web_mercator(0..=14)
        .rect_tile_size(512)
        .build()
        .map_err(|error| galileo::error::GalileoError::Configuration(error.to_string()))?;
    #[cfg(not(target_arch = "wasm32"))]
    let builder = {
        use super::vector_tiles::MapTileProcessor;
        use galileo::layer::vector_tile_layer::tile_provider::VectorTileProvider;
        let loader =
            http::HttpTileLoader::new(BaseTile::OpenFreeMap, tile_cache_dir, tile_cache_limit)?;
        let provider = VectorTileProvider::new(
            Arc::new(loader),
            Arc::new(MapTileProcessor::new(tile_schema.clone())),
        );
        VectorTileLayerBuilder::new_with_provider(provider)
    };
    #[cfg(target_arch = "wasm32")]
    let builder = VectorTileLayerBuilder::new_rest(|index: &TileIndex| {
        BaseTile::OpenFreeMap.tile_url(index.z as u8, index.x as u32, index.y as u32)
    });
    let mut builder = builder
        .with_tile_schema(tile_schema)
        .with_style(openfreemap_style(transparent_background))
        .with_fade_in_duration(web_time::Duration::ZERO);

    if let Some(messenger) = messenger {
        builder = builder.with_messenger(messenger);
    }

    Ok(builder.build()?)
}

fn openfreemap_style(transparent_background: bool) -> VectorTileStyle {
    let mut rules = Vec::new();

    if !transparent_background {
        rules.extend([
            polygon_rule("landcover", "#E5EBDD"),
            polygon_rule("landuse", "#EFE9DC"),
            polygon_rule("water", "#B9D7E8"),
            polygon_rule("building", "#D8D4CD"),
            line_rule("boundary", "#A8A49D", 1.0),
            line_rule("waterway", "#8FBED8", 1.2),
            line_rule("transportation", "#C4BBAA", 3.0),
            line_rule("transportation", "#FFFDF8", 1.8),
        ]);
    } else {
        rules.extend([
            line_rule("boundary", "#191C20", 3.0),
            line_rule("boundary", "#FFFFFF", 1.4),
            line_rule("waterway", "#14212B", 3.0),
            line_rule("waterway", "#94D9F1", 1.6),
            line_rule("transportation", "#151719", 4.0),
            line_rule("transportation", "#FFFDF3", 2.1),
        ]);
    }

    rules.push(place_label_rule(transparent_background));

    VectorTileStyle {
        rules,
        background: if transparent_background {
            Color::TRANSPARENT.into()
        } else {
            Color::from_hex("#F4F2ED").into()
        },
    }
}

fn polygon_rule(layer: &str, color: &'static str) -> StyleRule {
    StyleRule {
        layer_name: Some(layer.to_owned()),
        max_resolution: None,
        min_resolution: None,
        filter: None,
        symbol: VectorTileSymbol::Polygon(VectorTilePolygonSymbol {
            fill_color: Color::from_hex(color).into(),
        }),
    }
}

fn line_rule(layer: &str, color: &'static str, width: f64) -> StyleRule {
    StyleRule {
        layer_name: Some(layer.to_owned()),
        max_resolution: None,
        min_resolution: None,
        filter: None,
        symbol: VectorTileSymbol::Line(VectorTileLineSymbol {
            width: width.into(),
            stroke_color: Color::from_hex(color).into(),
            dasharray: None,
        }),
    }
}

fn place_label_rule(transparent_background: bool) -> StyleRule {
    StyleRule {
        layer_name: Some("place".to_owned()),
        max_resolution: None,
        min_resolution: None,
        filter: None,
        symbol: VectorTileSymbol::Label(VectorTileLabelSymbol {
            pattern: "{name}".to_owned(),
            text_style: VtTextStyle {
                font_family: vec!["Noto Sans".to_owned()],
                font_size: 12.0.into(),
                font_color: if transparent_background {
                    Color::WHITE.into()
                } else {
                    Color::from_hex("#30343A").into()
                },
                horizontal_alignment: HorizontalAlignment::Center,
                vertical_alignment: VerticalAlignment::Middle,
                weight: FontWeight::default(),
                style: FontStyle::default(),
                outline_width: 1.5.into(),
                outline_color: if transparent_background {
                    Color::from_hex("#101418").into()
                } else {
                    Color::WHITE.into()
                },
            },
        }),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn decoded_image_cache_limit() -> Option<u64> {
    #[cfg(target_os = "android")]
    {
        Some(64 * 1024 * 1024)
    }
    #[cfg(not(target_os = "android"))]
    {
        Some(192 * 1024 * 1024)
    }
}

pub fn switch_base_layer(
    map_state: &mut galileo_egui::EguiMapState,
    tile: BaseTile,
    previous_layer_count: usize,
    tile_cache_dir: Option<&std::path::Path>,
    tile_cache_limit: TileCacheLimit,
    custom: Option<&OnlineMapSource>,
) -> Result<BaseTile, GalileoError> {
    enum NewBaseLayers {
        Raster(RasterTileLayer),
        Vector(VectorTileLayer),
        Hybrid(RasterTileLayer, VectorTileLayer),
        #[cfg(not(target_arch = "wasm32"))]
        Overlay(VectorTileLayer, RasterTileLayer),
    }

    let new_layers = match tile {
        BaseTile::Custom(id) | BaseTile::CustomOverlay(id) => {
            let source = custom.filter(|source| source.id == id).ok_or_else(|| {
                galileo::error::GalileoError::Configuration(
                    "The saved server map is missing. Select another source.".into(),
                )
            })?;
            source
                .validate()
                .map_err(galileo::error::GalileoError::Configuration)?;
            if source.needs_configuration() {
                return Err(galileo::error::GalileoError::Configuration(
                    "Add your API key in the map source editor before using this source.".into(),
                )
                .into());
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let min = source.layers.iter().map(|l| l.min_zoom).min().unwrap_or(0);
                let max = source.layers.iter().map(|l| l.max_zoom).max().unwrap_or(18);
                let size = source.layers[0].tile_size;
                let schema = TileSchemaBuilder::web_mercator(min as u32..=max as u32)
                    .rect_tile_size(size)
                    .build()
                    .map_err(|e| galileo::error::GalileoError::Configuration(e.to_string()))?;
                let mut layer = RasterTileLayerBuilder::new_with_loader(
                    http::HttpTileLoader::custom(source.clone(), tile_cache_dir, tile_cache_limit)?,
                )
                .with_tile_schema(schema)
                .with_image_cache_limit_bytes(decoded_image_cache_limit())
                .with_messenger(map_state.messenger())
                .build()?;
                layer.set_fade_in_duration(web_time::Duration::ZERO);
                if matches!(tile, BaseTile::CustomOverlay(_)) {
                    NewBaseLayers::Overlay(
                        build_openfreemap_layer(
                            Some(map_state.messenger()),
                            tile_cache_dir,
                            tile_cache_limit,
                            false,
                        )?,
                        layer,
                    )
                } else {
                    NewBaseLayers::Raster(layer)
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                return Err(galileo::error::GalileoError::Configuration(
                    "Imported server maps are available in the native app.".into(),
                )
                .into());
            }
        }

        BaseTile::OpenFreeMap => NewBaseLayers::Vector(build_openfreemap_layer(
            Some(map_state.messenger()),
            tile_cache_dir,
            tile_cache_limit,
            false,
        )?),
        BaseTile::NasaGibsHybrid => NewBaseLayers::Hybrid(
            build_raster_tile_layer(
                BaseTile::NasaGibsTrueColor,
                Some(map_state.messenger()),
                tile_cache_dir,
                tile_cache_limit,
            )?,
            build_openfreemap_layer(
                Some(map_state.messenger()),
                tile_cache_dir,
                tile_cache_limit,
                true,
            )?,
        ),
        _ => NewBaseLayers::Raster(build_raster_tile_layer(
            tile,
            Some(map_state.messenger()),
            tile_cache_dir,
            tile_cache_limit,
        )?),
    };

    {
        let mut map = map_state.map_mut();
        let layers = map.layers_mut();

        for _ in 0..previous_layer_count.min(layers.len()) {
            layers.remove(0);
        }

        match new_layers {
            NewBaseLayers::Raster(layer) => {
                layers.insert(0, layer);
            }
            NewBaseLayers::Vector(layer) => {
                layers.insert(0, layer);
            }
            #[cfg(not(target_arch = "wasm32"))]
            NewBaseLayers::Overlay(vector, raster) => {
                layers.insert(0, vector);
                layers.insert(1, raster);
            }
            NewBaseLayers::Hybrid(raster, vector) => {
                layers.insert(0, raster);
                layers.insert(1, vector);
            }
        }

        map.redraw();
    }

    map_state.request_redraw();

    Ok(tile)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn switch_local_base_layer(
    map_state: &mut galileo_egui::EguiMapState,
    source: &LocalTileSource,
    previous_layer_count: usize,
) -> Result<(), GalileoError> {
    ensure_local_tile_format_enabled(source)?;
    let loader = LocalRasterLoader::open(source).map_err(|error| {
        galileo::error::GalileoError::Configuration(format!("Unable to open local tiles: {error}"))
    })?;
    enum LocalBaseLayer {
        Raster(RasterTileLayer),
        Vector(VectorTileLayer),
    }
    let layer = match loader {
        LocalRasterLoader::Mbtiles(loader) if loader.is_vector => {
            LocalBaseLayer::Vector(LocalVectorLoader::Mbtiles(loader).layer(map_state.messenger())?)
        }
        LocalRasterLoader::Pmtiles(loader) if loader.is_vector => {
            LocalBaseLayer::Vector(LocalVectorLoader::Pmtiles(loader).layer(map_state.messenger())?)
        }
        LocalRasterLoader::Directory(loader) if loader.is_vector => LocalBaseLayer::Vector(
            LocalVectorLoader::Directory(loader).layer(map_state.messenger())?,
        ),
        loader => {
            let mut builder = RasterTileLayerBuilder::new_with_loader(loader.clone())
                .with_image_cache_limit_bytes(decoded_image_cache_limit())
                .with_messenger(map_state.messenger());
            if let LocalRasterLoader::Directory(directory) = loader {
                let schema = directory
                    .tile_schema()
                    .map_err(galileo::error::GalileoError::Configuration)?;
                builder = builder.with_tile_schema(schema);
            }
            let mut layer = builder.build()?;
            layer.set_fade_in_duration(web_time::Duration::ZERO);
            LocalBaseLayer::Raster(layer)
        }
    };

    let mut map = map_state.map_mut();
    let layers = map.layers_mut();
    for _ in 0..previous_layer_count.min(layers.len()) {
        layers.remove(0);
    }
    match layer {
        LocalBaseLayer::Raster(layer) => {
            layers.insert(0, layer);
        }
        LocalBaseLayer::Vector(layer) => {
            layers.insert(0, layer);
        }
    }
    map.redraw();
    drop(map);
    map_state.request_redraw();
    Ok(())
}

#[cfg(target_arch = "wasm32")]
pub fn switch_local_base_layer(
    map_state: &mut galileo_egui::EguiMapState,
    source: &LocalTileSource,
    previous_layer_count: usize,
) -> Result<(), GalileoError> {
    ensure_local_tile_format_enabled(source)?;

    let browser_archive = BrowserTileArchiveDescriptor::parse(&source.path)
        .map_err(galileo::error::GalileoError::Configuration)?;
    if browser_archive
        .as_ref()
        .is_some_and(|archive| archive.chunked)
    {
        let layer = browser_archive::build_layer(source, map_state.messenger())?;
        let mut map = map_state.map_mut();
        let layers = map.layers_mut();
        for _ in 0..previous_layer_count.min(layers.len()) {
            layers.remove(0);
        }
        match layer {
            browser_archive::BrowserPmtilesLayer::Raster(layer) => layers.insert(0, layer),
            browser_archive::BrowserPmtilesLayer::Vector(layer) => layers.insert(0, layer),
        }
        map.redraw();
        drop(map);
        map_state.request_redraw();
        return Ok(());
    }

    let loader = BrowserLocalRasterLoader::new(source)?;
    let mut layer = RasterTileLayerBuilder::new_with_loader(loader)
        .with_messenger(map_state.messenger())
        .build()?;
    layer.set_fade_in_duration(web_time::Duration::ZERO);

    let mut map = map_state.map_mut();
    let layers = map.layers_mut();
    for _ in 0..previous_layer_count.min(layers.len()) {
        layers.remove(0);
    }
    layers.insert(0, layer);
    map.redraw();
    drop(map);
    map_state.request_redraw();
    Ok(())
}

fn ensure_local_tile_format_enabled(source: &LocalTileSource) -> Result<(), GalileoError> {
    if source.format == LocalTileFormat::Directory {
        return Err(galileo::error::GalileoError::Configuration(
            "XYZ folder import is temporarily unavailable. Use an MBTiles or PMTiles file."
                .to_owned(),
        )
        .into());
    }

    Ok(())
}

#[cfg(target_arch = "wasm32")]
pub fn validate_browser_tile_archive(format: LocalTileFormat, bytes: &[u8]) -> Result<(), String> {
    if format == LocalTileFormat::Directory {
        return Err(
            "XYZ tile ZIP import is temporarily unavailable. Use an MBTiles or PMTiles archive."
                .to_owned(),
        );
    }

    let max_size = match format {
        LocalTileFormat::Mbtiles => MAX_BROWSER_MBTILES_BYTES,
        LocalTileFormat::Pmtiles => MAX_BROWSER_PMTILES_BYTES,
        LocalTileFormat::Directory => 0,
    };
    if bytes.is_empty() || bytes.len() as u64 > max_size {
        return Err("Selected tile archive is outside the supported size limit.".to_owned());
    }

    match format {
        LocalTileFormat::Pmtiles => {
            let archive = pmtiles2::PMTiles::from_bytes(bytes)
                .map_err(|error| format!("Cannot read PMTiles archive: {error}"))?;
            if !matches!(
                archive.tile_type,
                pmtiles2::TileType::Mvt
                    | pmtiles2::TileType::Png
                    | pmtiles2::TileType::Jpeg
                    | pmtiles2::TileType::WebP
                    | pmtiles2::TileType::AVIF
            ) {
                return Err("This PMTiles archive uses an unsupported tile type.".to_owned());
            }
            if archive.tile_compression == pmtiles2::Compression::ZStd {
                return Err(
                    "Zstandard-compressed PMTiles are not supported in the browser.".to_owned(),
                );
            }
            Ok(())
        }
        LocalTileFormat::Mbtiles => {
            let connection = browser_mbtiles_connection(bytes)?;
            connection
                .query_row("SELECT 1 FROM tiles LIMIT 1", [], |_| Ok(()))
                .map_err(|error| format!("MBTiles archive has no readable tiles table: {error}"))
        }
        LocalTileFormat::Directory => Err(
            "XYZ tile ZIP import is temporarily unavailable. Use an MBTiles or PMTiles archive."
                .to_owned(),
        ),
    }
}

#[cfg(target_arch = "wasm32")]
pub fn validate_browser_pmtiles_header(
    bytes: &[u8],
    file_size: u64,
) -> Result<pmtiles2::Header, String> {
    if file_size < 127 || bytes.len() < 127 {
        return Err("PMTiles archive is shorter than its 127-byte header.".to_owned());
    }
    if file_size > MAX_BROWSER_PMTILES_BYTES {
        return Err("PMTiles archive exceeds the 4 GiB browser limit.".to_owned());
    }
    let header = pmtiles2::Header::from_bytes(bytes)
        .map_err(|error| format!("Cannot read PMTiles header: {error}"))?;
    if !matches!(
        header.tile_type,
        pmtiles2::TileType::Mvt
            | pmtiles2::TileType::Png
            | pmtiles2::TileType::Jpeg
            | pmtiles2::TileType::WebP
            | pmtiles2::TileType::AVIF
    ) {
        return Err(format!(
            "PMTiles tile type {:?} is not supported in the browser.",
            header.tile_type
        ));
    }
    if header.tile_compression == pmtiles2::Compression::ZStd
        || header.internal_compression == pmtiles2::Compression::ZStd
    {
        return Err("Zstandard-compressed PMTiles are not supported in the browser.".to_owned());
    }
    if matches!(header.tile_compression, pmtiles2::Compression::Unknown)
        || matches!(header.internal_compression, pmtiles2::Compression::Unknown)
    {
        return Err("PMTiles archive uses an unknown compression format.".to_owned());
    }
    if u32::from(header.min_zoom) > u32::from(header.max_zoom) || header.max_zoom > 30 {
        return Err("PMTiles archive has invalid zoom limits.".to_owned());
    }
    if header.root_directory_length > 64 * 1024 * 1024
        || header.json_metadata_length > 64 * 1024 * 1024
    {
        return Err(
            "PMTiles root directory or metadata exceeds the 64 MiB browser limit.".to_owned(),
        );
    }
    for (section, offset, length) in [
        (
            "root directory",
            header.root_directory_offset,
            header.root_directory_length,
        ),
        (
            "metadata",
            header.json_metadata_offset,
            header.json_metadata_length,
        ),
        (
            "leaf directory",
            header.leaf_directories_offset,
            header.leaf_directories_length,
        ),
        (
            "tile data",
            header.tile_data_offset,
            header.tile_data_length,
        ),
    ] {
        if offset > file_size || length > file_size.saturating_sub(offset) {
            return Err(format!(
                "PMTiles {section} section extends beyond the selected file."
            ));
        }
    }
    Ok(header)
}

#[cfg(target_arch = "wasm32")]
fn browser_mbtiles_connection(bytes: &[u8]) -> Result<rusqlite::Connection, String> {
    let mut connection = rusqlite::Connection::open_in_memory()
        .map_err(|error| format!("Cannot open MBTiles database: {error}"))?;
    connection
        .deserialize_read_exact(
            rusqlite::MAIN_DB,
            std::io::Cursor::new(bytes),
            bytes.len(),
            true,
        )
        .map_err(|error| format!("Cannot load MBTiles database: {error}"))?;
    Ok(connection)
}

#[cfg(target_arch = "wasm32")]
struct BrowserLocalRasterLoader {
    record_key: String,
    format: LocalTileFormat,
    archive: futures::lock::Mutex<Option<BrowserTileArchive>>,
}

#[cfg(target_arch = "wasm32")]
impl BrowserLocalRasterLoader {
    fn new(source: &LocalTileSource) -> Result<Self, GalileoError> {
        let archive = BrowserTileArchiveDescriptor::parse(&source.path)
            .map_err(galileo::error::GalileoError::Configuration)?
            .filter(|archive| !archive.chunked)
            .ok_or_else(|| {
                galileo::error::GalileoError::Configuration(
                    "Browser tile archive is missing from IndexedDB".to_owned(),
                )
            })?;
        Ok(Self {
            record_key: archive.record_key(),
            format: source.format,
            archive: futures::lock::Mutex::new(None),
        })
    }
}

#[cfg(target_arch = "wasm32")]
#[async_trait::async_trait(?Send)]
impl RasterTileLoader for BrowserLocalRasterLoader {
    async fn load(
        &self,
        index: TileIndex,
    ) -> Result<galileo::decoded_image::DecodedImage, galileo::error::GalileoError> {
        let bytes = {
            let mut archive = self.archive.lock().await;
            if archive.is_none() {
                let bytes = load(&self.record_key).await.ok_or_else(|| {
                    galileo::error::GalileoError::Generic(
                        "Local tile archive is missing from browser storage".to_owned(),
                    )
                })?;
                *archive = Some(
                    BrowserTileArchive::open(self.format, bytes).map_err(|error| {
                        galileo::error::GalileoError::Generic(format!(
                            "Cannot open local tile archive: {error}"
                        ))
                    })?,
                );
            }
            archive
                .as_mut()
                .expect("browser tile archive initialized")
                .tile(index)?
        };
        if bytes.len() > MAX_TILE_PAYLOAD_BYTES {
            return Err(galileo::error::GalileoError::Generic(
                "tile response exceeds size limit".into(),
            ));
        }
        galileo::platform::instance()
            .decode_tile_image(Bytes::from(bytes))
            .await
    }
}

#[cfg(target_arch = "wasm32")]
enum BrowserTileArchive {
    Mbtiles {
        connection: rusqlite::Connection,
        xyz_rows: bool,
    },
    Pmtiles {
        archive: pmtiles2::PMTiles<std::io::Cursor<Vec<u8>>>,
        compression: pmtiles2::Compression,
    },
    Directory {
        archive: zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
        root_prefix: String,
    },
}

#[cfg(target_arch = "wasm32")]
impl BrowserTileArchive {
    fn open(format: LocalTileFormat, bytes: Vec<u8>) -> Result<Self, String> {
        match format {
            LocalTileFormat::Mbtiles => {
                let connection = browser_mbtiles_connection(&bytes)?;
                let scheme = connection
                    .query_row(
                        "SELECT value FROM metadata WHERE name = 'scheme' LIMIT 1",
                        [],
                        |row| row.get::<_, String>(0),
                    )
                    .unwrap_or_else(|_| "tms".to_owned());
                Ok(Self::Mbtiles {
                    connection,
                    xyz_rows: scheme.eq_ignore_ascii_case("xyz"),
                })
            }
            LocalTileFormat::Pmtiles => {
                let archive = pmtiles2::PMTiles::from_bytes(bytes)
                    .map_err(|error| format!("Cannot open PMTiles archive: {error}"))?;
                let compression = archive.tile_compression;
                Ok(Self::Pmtiles {
                    archive,
                    compression,
                })
            }
            LocalTileFormat::Directory => {
                let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
                    .map_err(|error| format!("Cannot open XYZ tile ZIP: {error}"))?;
                let root_prefix = (0..archive.len())
                    .find_map(|index| {
                        let entry = archive.by_index(index).ok()?;
                        let name = entry.name().ok()?;
                        xyz_tile_prefix(name.as_ref())
                    })
                    .ok_or_else(|| "XYZ tile ZIP contains no z/x/y raster tiles.".to_owned())?;
                Ok(Self::Directory {
                    archive,
                    root_prefix,
                })
            }
        }
    }

    fn tile(&mut self, index: TileIndex) -> Result<Vec<u8>, galileo::error::GalileoError> {
        match self {
            Self::Mbtiles {
                connection,
                xyz_rows,
            } => {
                let y = if *xyz_rows {
                    index.y as u64
                } else {
                    (1_u64 << index.z)
                        .saturating_sub(1)
                        .saturating_sub(index.y as u64)
                };
                connection
                    .query_row(
                        "SELECT tile_data FROM tiles WHERE zoom_level = ?1 AND tile_column = ?2 AND tile_row = ?3 LIMIT 1",
                        rusqlite::params![index.z as i64, index.x as i64, y as i64],
                        |row| row.get(0),
                    )
                    .map_err(|error| match error {
                        rusqlite::Error::QueryReturnedNoRows => galileo::error::GalileoError::NotFound,
                        _ => galileo::error::GalileoError::Generic(format!("MBTiles read failed: {error}")),
                    })
            }
            Self::Pmtiles {
                archive,
                compression,
            } => {
                let bytes = archive
                    .get_tile(index.x as u64, index.y as u64, index.z as u8)
                    .map_err(|error| {
                        galileo::error::GalileoError::Generic(format!(
                            "PMTiles read failed: {error}"
                        ))
                    })?
                    .ok_or(galileo::error::GalileoError::NotFound)?;
                pmtiles2::util::decompress_all(*compression, &bytes).map_err(|error| {
                    galileo::error::GalileoError::Generic(format!(
                        "PMTiles decompression failed: {error}"
                    ))
                })
            }
            Self::Directory {
                archive,
                root_prefix,
            } => {
                for extension in ["png", "jpg", "jpeg", "webp", "avif"] {
                    let path = format!(
                        "{}{}/{}/{}.{}",
                        root_prefix, index.z, index.x, index.y, extension
                    );
                    let Ok(entry) = archive.by_name(&path) else {
                        continue;
                    };
                    let mut bytes = Vec::with_capacity(
                        entry.size().min(MAX_TILE_PAYLOAD_BYTES as u64) as usize,
                    );
                    entry
                        .take(MAX_TILE_PAYLOAD_BYTES as u64 + 1)
                        .read_to_end(&mut bytes)
                        .map_err(|error| {
                            galileo::error::GalileoError::Generic(format!(
                                "XYZ tile read failed: {error}"
                            ))
                        })?;
                    if bytes.len() > MAX_TILE_PAYLOAD_BYTES {
                        return Err(galileo::error::GalileoError::Generic(
                            "tile response exceeds size limit".into(),
                        ));
                    }
                    return Ok(bytes);
                }
                Err(galileo::error::GalileoError::NotFound)
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn xyz_tile_prefix(path: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let parts = normalized
        .trim_start_matches("./")
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    if parts.len() < 3 {
        return None;
    }
    let z = parts[parts.len() - 3];
    let x = parts[parts.len() - 2];
    let tile = parts[parts.len() - 1];
    let (y, extension) = tile.rsplit_once('.')?;
    if z.parse::<u8>().is_err()
        || x.parse::<u32>().is_err()
        || y.parse::<u32>().is_err()
        || !matches!(
            extension.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "avif"
        )
    {
        return None;
    }
    let prefix = &parts[..parts.len() - 3];
    if prefix.is_empty() {
        Some(String::new())
    } else {
        Some(format!("{}/", prefix.join("/")))
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
enum LocalRasterLoader {
    Mbtiles(MbtilesLoader),
    Pmtiles(PmtilesLoader),
    Directory(DirectoryLoader),
}

#[cfg(not(target_arch = "wasm32"))]
impl LocalRasterLoader {
    fn open(source: &LocalTileSource) -> Result<Self, String> {
        match source.format {
            LocalTileFormat::Mbtiles => MbtilesLoader::open(&source.path).map(Self::Mbtiles),
            LocalTileFormat::Pmtiles => PmtilesLoader::open(&source.path).map(Self::Pmtiles),
            LocalTileFormat::Directory => DirectoryLoader::open(&source.path).map(Self::Directory),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[async_trait::async_trait]
impl RasterTileLoader for LocalRasterLoader {
    async fn load(
        &self,
        index: TileIndex,
    ) -> Result<galileo::decoded_image::DecodedImage, galileo::error::GalileoError> {
        let loader = self.clone();
        let bytes = tokio::task::spawn_blocking(move || match loader {
            Self::Mbtiles(loader) => loader.tile(index),
            Self::Pmtiles(loader) => loader.tile(index),
            Self::Directory(loader) => loader.tile(index),
        })
        .await
        .map_err(|error| {
            galileo::error::GalileoError::Generic(format!("Local tile read task failed: {error}"))
        })??;
        if bytes.len() > MAX_TILE_PAYLOAD_BYTES {
            return Err(galileo::error::GalileoError::Generic(
                "tile response exceeds size limit".into(),
            ));
        }
        galileo::platform::instance()
            .decode_tile_image(Bytes::from(bytes))
            .await
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
struct MbtilesLoader {
    connection: Arc<std::sync::Mutex<rusqlite::Connection>>,
    connections: Arc<Vec<Arc<std::sync::Mutex<rusqlite::Connection>>>>,
    next_connection: Arc<AtomicUsize>,
    xyz_rows: bool,
    is_vector: bool,
    min_zoom: u32,
    max_zoom: u32,
}

#[cfg(not(target_arch = "wasm32"))]
impl MbtilesLoader {
    fn open(path: &str) -> Result<Self, String> {
        let connection = rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|error| error.to_string())?;
        let scheme = connection
            .query_row(
                "SELECT value FROM metadata WHERE name = 'scheme' LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap_or_else(|_| "tms".to_owned());
        let metadata = |name: &str| {
            connection
                .query_row(
                    "SELECT value FROM metadata WHERE name = ?1 LIMIT 1",
                    [name],
                    |row| row.get::<_, String>(0),
                )
                .ok()
        };
        let is_vector = metadata("format")
            .is_some_and(|format| matches!(format.to_ascii_lowercase().as_str(), "pbf" | "mvt"));
        let min_zoom = metadata("minzoom")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let max_zoom = metadata("maxzoom")
            .and_then(|value| value.parse().ok())
            .unwrap_or(14);
        if min_zoom > max_zoom || max_zoom > 30 {
            return Err("MBTiles has invalid zoom limits".to_owned());
        }
        let connection = Arc::new(std::sync::Mutex::new(connection));
        let mut connections = Vec::new();
        for _ in 1..local_tile_reader_count() {
            let reader = rusqlite::Connection::open_with_flags(
                path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .map_err(|error| error.to_string())?;
            connections.push(Arc::new(std::sync::Mutex::new(reader)));
        }
        Ok(Self {
            connection,
            connections: Arc::new(connections),
            next_connection: Arc::new(AtomicUsize::new(0)),
            xyz_rows: scheme.eq_ignore_ascii_case("xyz"),
            is_vector,
            min_zoom,
            max_zoom,
        })
    }

    fn tile(&self, index: TileIndex) -> Result<Vec<u8>, galileo::error::GalileoError> {
        let y = if self.xyz_rows {
            index.y as u64
        } else {
            (1_u64 << index.z)
                .saturating_sub(1)
                .saturating_sub(index.y as u64)
        };
        let reader =
            self.next_connection.fetch_add(1, Ordering::Relaxed) % (self.connections.len() + 1);
        let connection = if reader == 0 {
            &self.connection
        } else {
            &self.connections[reader - 1]
        }
        .lock()
        .map_err(|_| galileo::error::GalileoError::IO)?;
        connection
            .prepare_cached(
                "SELECT tile_data FROM tiles WHERE zoom_level = ?1 AND tile_column = ?2 AND tile_row = ?3 LIMIT 1",
            )
            .and_then(|mut statement| {
                statement.query_row(
                    rusqlite::params![index.z as i64, index.x as i64, y as i64],
                    |row| row.get(0),
                )
            })
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => galileo::error::GalileoError::NotFound,
                _ => galileo::error::GalileoError::Generic(format!("MBTiles read failed: {error}")),
            })
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
struct PmtilesLoader {
    archive: Arc<std::sync::Mutex<pmtiles2::PMTiles<std::fs::File>>>,
    archives: Arc<Vec<Arc<std::sync::Mutex<pmtiles2::PMTiles<std::fs::File>>>>>,
    next_archive: Arc<AtomicUsize>,
    compression: pmtiles2::Compression,
    is_vector: bool,
    min_zoom: u32,
    max_zoom: u32,
}

#[cfg(not(target_arch = "wasm32"))]
impl PmtilesLoader {
    fn open(path: &str) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
        let archive = pmtiles2::PMTiles::from_reader(file).map_err(|error| error.to_string())?;
        if !matches!(
            archive.tile_type,
            pmtiles2::TileType::Mvt
                | pmtiles2::TileType::Png
                | pmtiles2::TileType::Jpeg
                | pmtiles2::TileType::WebP
                | pmtiles2::TileType::AVIF
        ) {
            return Err(format!(
                "Unsupported PMTiles tile type: {:?}",
                archive.tile_type
            ));
        }
        let compression = archive.tile_compression;
        let is_vector = archive.tile_type == pmtiles2::TileType::Mvt;
        let min_zoom = u32::from(archive.min_zoom);
        let max_zoom = u32::from(archive.max_zoom);
        if min_zoom > max_zoom || max_zoom > 30 {
            return Err("PMTiles has invalid zoom limits".to_owned());
        }
        let archive = Arc::new(std::sync::Mutex::new(archive));
        let mut archives = Vec::new();
        for _ in 1..local_tile_reader_count() {
            let reader = std::fs::File::open(path).map_err(|error| error.to_string())?;
            let reader =
                pmtiles2::PMTiles::from_reader(reader).map_err(|error| error.to_string())?;
            archives.push(Arc::new(std::sync::Mutex::new(reader)));
        }
        Ok(Self {
            archive,
            archives: Arc::new(archives),
            next_archive: Arc::new(AtomicUsize::new(0)),
            compression,
            is_vector,
            min_zoom,
            max_zoom,
        })
    }

    fn tile(&self, index: TileIndex) -> Result<Vec<u8>, galileo::error::GalileoError> {
        let reader = self.next_archive.fetch_add(1, Ordering::Relaxed) % (self.archives.len() + 1);
        let archive = if reader == 0 {
            &self.archive
        } else {
            &self.archives[reader - 1]
        };
        let bytes = archive
            .lock()
            .map_err(|_| galileo::error::GalileoError::IO)?
            .get_tile(index.x as u64, index.y as u64, index.z as u8)
            .map_err(|error| {
                galileo::error::GalileoError::Generic(format!("PMTiles read failed: {error}"))
            })?
            .ok_or(galileo::error::GalileoError::NotFound)?;
        pmtiles2::util::decompress_all(self.compression, &bytes).map_err(|error| {
            galileo::error::GalileoError::Generic(format!("PMTiles decompression failed: {error}"))
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
struct DirectoryLoader {
    root: String,
    is_vector: bool,
    min_zoom: u32,
    max_zoom: u32,
    tile_bounds: Option<galileo::galileo_types::cartesian::Rect>,
}

#[cfg(not(target_arch = "wasm32"))]
impl DirectoryLoader {
    fn open(root: &str) -> Result<Self, String> {
        let metadata_document = if root.starts_with("content://") {
            #[cfg(target_os = "android")]
            {
                read_xyz_tile_metadata(root)?
                    .map(|json| serde_json::from_str::<serde_json::Value>(&json))
                    .transpose()
                    .map_err(|error| format!("Invalid XYZ tile metadata: {error}"))?
            }
            #[cfg(not(target_os = "android"))]
            {
                None
            }
        } else {
            let root_path = Path::new(root);
            if !root_path.is_dir() {
                return Err("XYZ tile source is not a readable directory".to_owned());
            }
            let metadata_path = root_path.join("metadata.json");
            match fs::read_to_string(metadata_path) {
                Ok(json) => Some(
                    serde_json::from_str::<serde_json::Value>(&json)
                        .map_err(|error| format!("Invalid XYZ tile metadata: {error}"))?,
                ),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(format!("Cannot read XYZ tile metadata: {error}")),
            }
        };

        let metadata = metadata_document
            .as_ref()
            .and_then(|document| document.get("metadata"))
            .or(metadata_document.as_ref());
        let format = metadata
            .and_then(|value| value.get("format"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let is_vector = matches!(format.to_ascii_lowercase().as_str(), "pbf" | "mvt");

        let mut zooms = metadata_document
            .as_ref()
            .and_then(|document| document.get("zooms"))
            .and_then(serde_json::Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(serde_json::Value::as_u64)
                    .filter(|zoom| *zoom <= 30)
                    .map(|zoom| zoom as u32)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if zooms.is_empty() && !root.starts_with("content://") {
            zooms = fs::read_dir(root)
                .map_err(|error| format!("Cannot list XYZ tile directory: {error}"))?
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .filter_map(|entry| {
                    let name = entry.file_name();
                    name.to_str()?.parse::<u32>().ok()
                })
                .filter(|zoom| *zoom <= 30)
                .collect();
        }
        zooms.sort_unstable();
        zooms.dedup();

        let metadata_min = metadata
            .and_then(|value| value.get("minzoom"))
            .and_then(|value| value.as_u64().or_else(|| value.as_str()?.parse().ok()))
            .filter(|zoom| *zoom <= 30)
            .map(|zoom| zoom as u32);
        let metadata_max = metadata
            .and_then(|value| value.get("maxzoom"))
            .and_then(|value| value.as_u64().or_else(|| value.as_str()?.parse().ok()))
            .filter(|zoom| *zoom <= 30)
            .map(|zoom| zoom as u32);
        let (min_zoom, max_zoom) =
            if let (Some(min), Some(max)) = (zooms.first().copied(), zooms.last().copied()) {
                (min, max)
            } else {
                (metadata_min.unwrap_or(0), metadata_max.unwrap_or(18))
            };
        if min_zoom > max_zoom {
            return Err("XYZ tile directory has invalid zoom limits".to_owned());
        }
        let coverage = metadata_document
            .as_ref()
            .and_then(|document| document.get("coverage"))
            .and_then(parse_xyz_tile_coverage)
            .or_else(|| {
                (!root.starts_with("content://"))
                    .then(|| scan_xyz_tile_coverage(root, max_zoom))
                    .flatten()
            });
        let tile_bounds = coverage.map(XyzTileCoverage::projected_bounds).or_else(|| {
            metadata
                .and_then(|value| value.get("bounds"))
                .and_then(serde_json::Value::as_str)
                .and_then(parse_xyz_bounds)
        });

        Ok(Self {
            root: root.to_owned(),
            is_vector,
            min_zoom,
            max_zoom,
            tile_bounds,
        })
    }

    fn tile_schema(&self) -> Result<galileo::TileSchema, String> {
        let mut builder = TileSchemaBuilder::web_mercator(self.min_zoom..=self.max_zoom);
        if let Some(bounds) = self.tile_bounds {
            builder = builder.tile_bounds(bounds);
        }
        builder
            .build()
            .map_err(|error| format!("Invalid XYZ tile zoom levels: {error}"))
    }

    fn tile(&self, index: TileIndex) -> Result<Vec<u8>, galileo::error::GalileoError> {
        let y = index.y as u32;
        #[cfg(target_os = "android")]
        if self.root.starts_with("content://") {
            return read_xyz_tile(&self.root, index.z, index.x as u32, y)
                .map_err(galileo::error::GalileoError::FsIo)?
                .ok_or(galileo::error::GalileoError::NotFound);
        }

        let extensions: &[&str] = if self.is_vector {
            &["pbf", "mvt", "jpg", "jpeg", "png", "webp", "avif"]
        } else {
            &["png", "jpg", "jpeg", "webp", "avif"]
        };
        for extension in extensions {
            let path = Path::new(&self.root)
                .join(index.z.to_string())
                .join(index.x.to_string())
                .join(format!("{y}.{extension}"));
            match std::fs::read(path) {
                Ok(bytes) => return Ok(bytes),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(galileo::error::GalileoError::NotFound)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_xyz_bounds(bounds: &str) -> Option<galileo::galileo_types::cartesian::Rect> {
    const R: f64 = 6_378_137.0;
    const MAX_LATITUDE: f64 = 85.051_128_78;

    let values = bounds
        .split(',')
        .map(str::trim)
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let [min_lon, min_lat, max_lon, max_lat] = values.as_slice() else {
        return None;
    };
    if !min_lon.is_finite()
        || !min_lat.is_finite()
        || !max_lon.is_finite()
        || !max_lat.is_finite()
        || min_lon >= max_lon
        || min_lat >= max_lat
    {
        return None;
    }

    let project = |lon: f64, lat: f64| {
        let latitude = lat.clamp(-MAX_LATITUDE, MAX_LATITUDE).to_radians();
        (
            R * lon.clamp(-180.0, 180.0).to_radians(),
            R * (std::f64::consts::FRAC_PI_4 + latitude / 2.0).tan().ln(),
        )
    };
    let (x_min, y_min) = project(*min_lon, *min_lat);
    let (x_max, y_max) = project(*max_lon, *max_lat);
    (x_min < x_max && y_min < y_max)
        .then(|| galileo::galileo_types::cartesian::Rect::new(x_min, y_min, x_max, y_max))
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy)]
struct XyzTileCoverage {
    zoom: u32,
    min_x: u32,
    max_x: u32,
    min_y: u32,
    max_y: u32,
}

#[cfg(not(target_arch = "wasm32"))]
impl XyzTileCoverage {
    fn projected_bounds(self) -> galileo::galileo_types::cartesian::Rect {
        const WORLD: f64 = 20_037_508.342_789_244;
        let tile_span = (WORLD * 2.0) / (1_u64 << self.zoom) as f64;
        galileo::galileo_types::cartesian::Rect::new(
            -WORLD + f64::from(self.min_x) * tile_span,
            WORLD - (f64::from(self.max_y) + 1.0) * tile_span,
            -WORLD + (f64::from(self.max_x) + 1.0) * tile_span,
            WORLD - f64::from(self.min_y) * tile_span,
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_xyz_tile_coverage(value: &serde_json::Value) -> Option<XyzTileCoverage> {
    Some(XyzTileCoverage {
        zoom: u32::try_from(value.get("zoom")?.as_u64()?).ok()?,
        min_x: u32::try_from(value.get("minX")?.as_u64()?).ok()?,
        max_x: u32::try_from(value.get("maxX")?.as_u64()?).ok()?,
        min_y: u32::try_from(value.get("minY")?.as_u64()?).ok()?,
        max_y: u32::try_from(value.get("maxY")?.as_u64()?).ok()?,
    })
    .filter(|coverage| {
        coverage.zoom <= 30 && coverage.min_x <= coverage.max_x && coverage.min_y <= coverage.max_y
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn scan_xyz_tile_coverage(root: &str, zoom: u32) -> Option<XyzTileCoverage> {
    let mut min_x = u32::MAX;
    let mut max_x = 0;
    let mut min_y = u32::MAX;
    let mut max_y = 0;
    let zoom_dir = Path::new(root).join(zoom.to_string());
    for x_dir in fs::read_dir(zoom_dir).ok()?.filter_map(Result::ok) {
        if !x_dir.file_type().ok()?.is_dir() {
            continue;
        }
        let Some(x) = x_dir.file_name().to_str()?.parse::<u32>().ok() else {
            continue;
        };
        for tile in fs::read_dir(x_dir.path()).ok()?.filter_map(Result::ok) {
            if !tile.file_type().ok()?.is_file() {
                continue;
            }
            let Some(y) = tile
                .path()
                .file_stem()
                .and_then(|value| value.to_str())
                .and_then(|value| value.parse::<u32>().ok())
            else {
                continue;
            };
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    (min_x != u32::MAX && min_y != u32::MAX).then_some(XyzTileCoverage {
        zoom,
        min_x,
        max_x,
        min_y,
        max_y,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod local_tests {
    use super::*;

    #[test]
    fn tile_cache_expires_without_losing_offline_copy() {
        let root = temp_path("cache");
        let cache = BoundedTileCache::new(&root, None, std::time::Duration::from_secs(60)).unwrap();
        let url = BaseTile::OpenFreeMap.tile_url(0, 0, 0);
        let bytes = Bytes::from_static(b"cached tile");
        cache.insert(&url, &bytes).unwrap();
        assert_eq!(cache.get(&url), Some(bytes.clone()));
        let file = fs::OpenOptions::new()
            .write(true)
            .open(cache.path_for(&url))
            .unwrap();
        file.set_modified(SystemTime::now() - std::time::Duration::from_secs(120))
            .unwrap();
        assert_eq!(cache.get(&url), None);
        assert_eq!(cache.get_stale(&url), Some(bytes.clone()));
        cache.insert(&url, &bytes).unwrap();
        assert_eq!(cache.get(&url), Some(bytes));
        drop(file);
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

    #[test]
    fn mbtiles_reads_tms_rows() {
        let path = temp_path("mbtiles");
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE metadata (name TEXT, value TEXT);
                 CREATE TABLE tiles (
                    zoom_level INTEGER,
                    tile_column INTEGER,
                    tile_row INTEGER,
                    tile_data BLOB
                 );",
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![2_i64, 1_i64, 2_i64, vec![1_u8, 2, 3]],
            )
            .unwrap();
        drop(connection);

        let loader = MbtilesLoader::open(path.to_str().unwrap()).unwrap();
        assert_eq!(loader.tile(TileIndex::new(1, 1, 2)).unwrap(), vec![1, 2, 3]);
        drop(loader);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn pmtiles_reads_and_decompresses_raster_tiles() {
        let path = temp_path("pmtiles");
        let mut archive =
            pmtiles2::PMTiles::new(pmtiles2::TileType::Png, pmtiles2::Compression::None);
        archive
            .add_tile(pmtiles2::util::tile_id(2, 1, 1), vec![4_u8, 5, 6])
            .unwrap();
        let mut output = std::fs::File::create(&path).unwrap();
        archive.to_writer(&mut output).unwrap();
        drop(output);

        let loader = PmtilesLoader::open(path.to_str().unwrap()).unwrap();
        assert_eq!(loader.tile(TileIndex::new(1, 1, 2)).unwrap(), vec![4, 5, 6]);
        drop(loader);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn xyz_directory_reads_common_raster_extensions() {
        let root = std::env::temp_dir().join(format!("felrax-xyz-{}", uuid::Uuid::new_v4()));
        let tile_dir = root.join("3").join("4");
        std::fs::create_dir_all(&tile_dir).unwrap();
        std::fs::write(tile_dir.join("5.jpg"), [7_u8, 8, 9]).unwrap();

        let root = root.to_string_lossy().into_owned();
        let loader = DirectoryLoader::open(&root).unwrap();
        assert_eq!(loader.tile(TileIndex::new(4, 5, 3)).unwrap(), vec![7, 8, 9]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
