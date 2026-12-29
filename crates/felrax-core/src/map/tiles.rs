//! Tiles handling for map rendering.

mod online;
mod session;

#[cfg(target_arch = "wasm32")]
mod browser_archive;
#[cfg(target_arch = "wasm32")]
mod browser_local;
#[cfg(not(target_arch = "wasm32"))]
pub(in crate::map) mod cache;
#[cfg(not(target_arch = "wasm32"))]
mod http;
#[cfg(not(target_arch = "wasm32"))]
mod native_local;
#[cfg(not(target_arch = "wasm32"))]
mod vector_archive;

use crate::profile::OnlineMapSource;
pub use crate::profile::{LocalTileFormat, LocalTileSource};
use galileo::error::GalileoError;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(in crate::map) use online::openfreemap_style;
pub use online::switch_base_layer;
use serde::{Deserialize, Serialize};
pub use session::{
    ActiveTileSelection, apply_tile_cache_limit, restore_active_tile, select_local_tile,
    select_online_tile,
};
use std::fmt;

#[cfg(target_arch = "wasm32")]
pub use browser_local::{
    switch_local_base_layer, validate_browser_pmtiles_header, validate_browser_tile_archive,
};

#[cfg(not(target_arch = "wasm32"))]
pub use cache::{TileCacheStats, tile_cache_stats, tile_cache_stats_for_tile};

#[cfg(not(target_arch = "wasm32"))]
pub use native_local::switch_local_base_layer;

const MAX_TILE_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;

pub(super) fn remove_base_layers(layers: &mut galileo::LayerCollection, count: usize) {
    let indices: Vec<_> = layers
        .iter()
        .enumerate()
        .take_while(|(_, layer)| {
            let base = layer.as_any().is::<galileo::layer::RasterTileLayer>()
                || layer.as_any().is::<galileo::layer::VectorTileLayer>();
            #[cfg(not(target_arch = "wasm32"))]
            let base = base || super::terrain_scene::is_terrain_layer(*layer);
            base
        })
        .filter(|(_, layer)| {
            layer.as_any().is::<galileo::layer::RasterTileLayer>()
                || layer.as_any().is::<galileo::layer::VectorTileLayer>()
        })
        .take(count)
        .map(|(index, _)| index)
        .collect();
    for index in indices.into_iter().rev() {
        layers.remove(index);
    }
}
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

fn ensure_local_tile_format_enabled(source: &LocalTileSource) -> Result<(), GalileoError> {
    if source.format == LocalTileFormat::Directory {
        return Err(galileo::error::GalileoError::Configuration(
            "XYZ folder import is temporarily unavailable. Use an MBTiles or PMTiles file."
                .to_owned(),
        ));
    }

    Ok(())
}
