use crate::UiError;
#[cfg(not(target_arch = "wasm32"))]
use bytes::Bytes;
use felrax_core::profile::TileCacheLimit;
use galileo::Messenger;
use galileo::layer::RasterTileLayer;
#[cfg(not(target_arch = "wasm32"))]
use galileo::layer::data_provider::{FileCachePathModifier, PersistentCacheController};
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;
#[cfg(not(target_arch = "wasm32"))]
use galileo::layer::raster_tile_layer::RasterTileLoader;
#[cfg(not(target_arch = "wasm32"))]
use galileo::platform::PlatformService;
use galileo::tile_schema::TileIndex;
use serde::{Deserialize, Serialize};
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    collections::HashMap,
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};
use std::{fmt, path::Path};

const MAX_TILE_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocalTileFormat {
    Mbtiles,
    Pmtiles,
    Directory,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalTileSource {
    pub id: String,
    pub name: String,
    pub path: String,
    pub format: LocalTileFormat,
    pub size_mb: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum BaseTile {
    Osm,

    GoogleRoadmapStandard,
    GoogleRoadmapAlt,
    GoogleRoadmapNoPoi,
    GoogleSatelliteOnly,
    GoogleHybrid,
    GoogleTerrain,

    BingMaps,
    BingSatellite,
    BingHybrid,

    EsriClarity,
    EsriNatGeoWorld,
    EsriUsaTopoMaps,
    EsriWorldTopo,

    UsgsBasemap,
    UsgsImageryOnly,
    UsgsImageryTopo,
    UsgsShadedRelief,

    NaipUsdaConusPrime,

    OpenTopoMap,
    MtbMapCzEurope,
    MichelinOsm,
    CycleOsm,

    OpenSeaMapBaseChart,
    OpenSeaMapSeamarks,

    PolandOrtofotoStd,

    BasemapDeRasterFarbe,
    BasemapDeRasterGrau,

    CanadaTransportation,
    CanadaToporama,

    GrgGoogleRoadOnlyOverlay,
    GrgGoogleTerrainShadingOverlay,
    GrgWaymarkedTrailsCycleRoutesOverlay,

    FemaNfhlFloodHazardZones,
}

#[derive(Clone, Copy, Debug)]
enum TileEndpoint {
    Xyz {
        template: &'static str,
        server_parts: &'static [&'static str],
    },
    QuadKey {
        template: &'static str,
    },
    Wms {
        base_url: &'static str,
        version: &'static str,
        layers: &'static str,
        crs: &'static str,
        format: &'static str,
        transparent: bool,
        extra_params: &'static str,
    },
}

impl BaseTile {
    fn endpoint(self) -> Option<TileEndpoint> {
        match self {
            BaseTile::Osm => None,

            BaseTile::GoogleRoadmapStandard => {
                Some(xyz("https://mt1.google.com/vt/lyrs=m&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GoogleRoadmapAlt => {
                Some(xyz("https://mt1.google.com/vt/lyrs=r&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GoogleRoadmapNoPoi => Some(xyz(
                "https://mt1.google.com/vt/lyrs=m&x={$x}&y={$y}&z={$z}&s=Gal&apistyle=s.t%3A2%7Cs.e%3Al%7Cp.v%3Aoff",
            )),
            BaseTile::GoogleSatelliteOnly => {
                Some(xyz("https://mt1.google.com/vt/lyrs=s&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GoogleHybrid => {
                Some(xyz("https://mt1.google.com/vt/lyrs=y&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GoogleTerrain => {
                Some(xyz("https://mt1.google.com/vt/lyrs=p&x={$x}&y={$y}&z={$z}"))
            }

            BaseTile::BingMaps => Some(quad(
                "https://r0.ortho.tiles.virtualearth.net/tiles/r{$q}.png?g=45",
            )),
            BaseTile::BingSatellite => Some(quad(
                "https://ecn.t2.tiles.virtualearth.net/tiles/a{$q}?g=761&mkt=en-us",
            )),
            BaseTile::BingHybrid => Some(quad(
                "https://ecn.t2.tiles.virtualearth.net/tiles/h{$q}?g=761&mkt=en-us",
            )),

            BaseTile::EsriClarity => Some(xyz(
                "https://clarity.maptiles.arcgis.com/arcgis/rest/services/World_Imagery/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::EsriNatGeoWorld => Some(xyz(
                "https://server.arcgisonline.com/ArcGIS/rest/services/NatGeo_World_Map/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::EsriUsaTopoMaps => Some(xyz(
                "https://server.arcgisonline.com/ArcGIS/rest/services/USA_Topo_Maps/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::EsriWorldTopo => Some(xyz(
                "https://server.arcgisonline.com/ArcGIS/rest/services/World_Topo_Map/MapServer/tile/{$z}/{$y}/{$x}",
            )),

            BaseTile::UsgsBasemap => Some(xyz(
                "https://basemap.nationalmap.gov/ArcGIS/rest/services/USGSTopo/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::UsgsImageryOnly => Some(xyz(
                "https://basemap.nationalmap.gov/ArcGIS/rest/services/USGSImageryOnly/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::UsgsImageryTopo => Some(xyz(
                "https://basemap.nationalmap.gov/ArcGIS/rest/services/USGSImageryTopo/MapServer/tile/{$z}/{$y}/{$x}",
            )),
            BaseTile::UsgsShadedRelief => Some(xyz(
                "https://basemap.nationalmap.gov/arcgis/rest/services/USGSShadedReliefOnly/MapServer/tile/{$z}/{$y}/{$x}",
            )),

            BaseTile::NaipUsdaConusPrime => Some(xyz(
                "https://gis.apfo.usda.gov/arcgis/rest/services/NAIP/USDA_CONUS_PRIME/ImageServer/tile/{$z}/{$y}/{$x}",
            )),

            BaseTile::OpenTopoMap => Some(xyz_parts(
                "https://{$serverpart}.tile.opentopomap.org/{$z}/{$x}/{$y}.png",
                &["a", "b", "c"],
            )),
            BaseTile::MtbMapCzEurope => {
                Some(xyz("http://tile.mtbmap.cz/mtbmap_tiles/{$z}/{$x}/{$y}.png"))
            }
            BaseTile::MichelinOsm => Some(xyz_parts(
                "https://map{$serverpart}.viamichelin.com/map/mapdirect?map=viamichelin&z={$z}&x={$x}&y={$y}&format=png&version=201901161110&layer=background&locale=default&cs=1&protocol=https",
                &["1", "2", "3", "4"],
            )),
            BaseTile::CycleOsm => Some(xyz_parts(
                "https://{$serverpart}.tile-cyclosm.openstreetmap.fr/cyclosm/{$z}/{$x}/{$y}.png",
                &["a", "b", "c"],
            )),

            BaseTile::OpenSeaMapBaseChart => Some(xyz_parts(
                "https://{$serverpart}.openseamap.org/tiles/base/{$z}/{$x}/{$y}.png",
                &["t1", "t2", "t3"],
            )),
            BaseTile::OpenSeaMapSeamarks => Some(xyz_parts(
                "https://{$serverpart}.openseamap.org/seamark/{$z}/{$x}/{$y}.png",
                &["t1", "t2", "t3"],
            )),

            BaseTile::PolandOrtofotoStd => Some(xyz(
                "https://mapy.geoportal.gov.pl/wss/service/PZGIK/ORTO/WMTS/StandardResolution?SERVICE=WMTS&REQUEST=GetTile&VERSION=1.0.0&LAYER=ORTOFOTOMAPA&STYLE=default&TILEMATRIXSET=EPSG:3857&TILEMATRIX={$z}&TILEROW={$y}&TILECOL={$x}&FORMAT=image/jpeg",
            )),

            BaseTile::BasemapDeRasterFarbe => Some(wms(
                "https://sgx.geodatenzentrum.de/wms_basemapde?",
                "1.3.0",
                "de_basemapde_web_raster_farbe",
                "EPSG:3857",
                "image/png",
                false,
                "",
            )),
            BaseTile::BasemapDeRasterGrau => Some(wms(
                "https://sgx.geodatenzentrum.de/wms_basemapde?",
                "1.3.0",
                "de_basemapde_web_raster_grau",
                "EPSG:3857",
                "image/png",
                false,
                "",
            )),

            BaseTile::CanadaTransportation => Some(wms(
                "https://maps.geogratis.gc.ca/wms/CBMT?",
                "1.1.1",
                "CBMT",
                "EPSG:3857",
                "image/jpeg",
                false,
                "",
            )),
            BaseTile::CanadaToporama => Some(wms(
                "https://maps.geogratis.gc.ca/wms/toporama_en?",
                "1.1.1",
                "WMS-Toporama",
                "EPSG:3857",
                "image/jpeg",
                false,
                "",
            )),

            BaseTile::GrgGoogleRoadOnlyOverlay => {
                Some(xyz("https://mt1.google.com/vt/lyrs=h&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GrgGoogleTerrainShadingOverlay => {
                Some(xyz("https://mt1.google.com/vt/lyrs=t&x={$x}&y={$y}&z={$z}"))
            }
            BaseTile::GrgWaymarkedTrailsCycleRoutesOverlay => Some(xyz(
                "https://tile.waymarkedtrails.org/cycling/{$z}/{$x}/{$y}.png",
            )),

            BaseTile::FemaNfhlFloodHazardZones => Some(wms(
                "https://hazards.fema.gov:443/arcgis/services/public/NFHLWMS/MapServer/WMSServer?",
                "1.3.0",
                "12",
                "EPSG:4326",
                "image/png",
                true,
                "STYLES=default",
            )),
        }
    }

    fn tile_url(self, z: u8, x: u32, y: u32) -> String {
        match self.endpoint() {
            Some(TileEndpoint::Xyz {
                template,
                server_parts,
            }) => expand_template(template, server_parts, z, x, y),

            Some(TileEndpoint::QuadKey { template }) => template.replace("{$q}", &quadkey(z, x, y)),

            Some(TileEndpoint::Wms {
                base_url,
                version,
                layers,
                crs,
                format,
                transparent,
                extra_params,
            }) => wms_url(
                base_url,
                version,
                layers,
                crs,
                format,
                transparent,
                extra_params,
                z,
                x,
                y,
            ),

            None => {
                format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png")
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default)]
pub struct TileCacheStats {
    pub files: u64,
    pub bytes: u64,
}

#[cfg(not(target_arch = "wasm32"))]
struct BoundedTileCache {
    root: PathBuf,
    modifier: Option<Arc<FileCachePathModifier>>,
    max_bytes: Option<u64>,
    trim_running: Arc<AtomicBool>,
    access_times: Arc<parking_lot::Mutex<HashMap<PathBuf, SystemTime>>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl BoundedTileCache {
    fn new(
        root: &Path,
        max_bytes: Option<u64>,
        modifier: Option<Box<FileCachePathModifier>>,
    ) -> Result<Self, galileo::error::GalileoError> {
        fs::create_dir_all(root).map_err(|error| {
            galileo::error::GalileoError::FsIo(format!(
                "failed to initialize tile cache folder {:?}: {error}",
                root
            ))
        })?;
        let cache = Self {
            root: root.to_path_buf(),
            modifier: modifier.map(Arc::from),
            max_bytes,
            trim_running: Arc::new(AtomicBool::new(false)),
            access_times: Arc::new(parking_lot::Mutex::new(HashMap::new())),
        };
        cache.schedule_trim();
        Ok(cache)
    }

    fn path_for(&self, key: &str) -> PathBuf {
        let stripped = key
            .strip_prefix("http://")
            .or_else(|| key.strip_prefix("https://"))
            .unwrap_or(key);
        let path = self
            .modifier
            .as_ref()
            .map(|modifier| modifier(stripped))
            .unwrap_or_else(|| stripped.to_owned());
        self.root.join(Path::new(&path))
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
        let root = self.root.clone();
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
        if fs::metadata(&path).ok()?.len() > MAX_TILE_PAYLOAD_BYTES as u64 {
            let _ = fs::remove_file(&path);
            self.access_times.lock().remove(&path);
            return None;
        }
        let bytes = fs::read(&path).ok()?;
        if self.max_bytes.is_some() {
            self.access_times.lock().insert(path, SystemTime::now());
        }
        Some(bytes.into())
    }

    fn insert(&self, key: &str, data: &Bytes) -> Result<(), galileo::error::GalileoError> {
        let path = self.path_for(key);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, data)?;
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
    let prefix = tile_cache_prefix(tile);
    let quad_key_tiles = matches!(tile.endpoint(), Some(TileEndpoint::QuadKey { .. }));
    let mut entries = Vec::new();
    collect_cache_files(root, &mut entries);
    let prefix = prefix.trim_end_matches('/');
    entries.retain(|(path, _, _)| {
        let relative = path
            .strip_prefix(root)
            .ok()
            .map(|value| value.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        relative == prefix
            || relative.strip_prefix(prefix).is_some_and(|suffix| {
                suffix.starts_with('/')
                    || suffix.starts_with('?')
                    || suffix.starts_with('&')
                    || quad_key_tiles
            })
    });
    TileCacheStats {
        files: entries.len() as u64,
        bytes: entries.iter().map(|(_, size, _)| *size).sum(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn tile_cache_prefix(tile: BaseTile) -> String {
    let url = tile.tile_url(0, 0, 0);
    let stripped = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(&url);
    let path = stripped.split('?').next().unwrap_or(stripped);
    if let Some(prefix) = path.split("&x=0").next() {
        return prefix.to_owned();
    }
    if let Some(index) = path.find("/0/0/0") {
        return path[..index].to_owned();
    }
    path.to_owned()
}

impl fmt::Display for BaseTile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            BaseTile::Osm => "OSM",

            BaseTile::GoogleRoadmapStandard => "Google Roadmap Standard",
            BaseTile::GoogleRoadmapAlt => "Google Roadmap Alt",
            BaseTile::GoogleRoadmapNoPoi => "Google Roadmap No POI",
            BaseTile::GoogleSatelliteOnly => "Google Satellite Only",
            BaseTile::GoogleHybrid => "Google Hybrid",
            BaseTile::GoogleTerrain => "Google Terrain",

            BaseTile::BingMaps => "Bing Maps",
            BaseTile::BingSatellite => "Bing Satellite",
            BaseTile::BingHybrid => "Bing Hybrid",

            BaseTile::EsriClarity => "Esri Clarity",
            BaseTile::EsriNatGeoWorld => "Esri Nat Geo World",
            BaseTile::EsriUsaTopoMaps => "Esri USA Topo Maps",
            BaseTile::EsriWorldTopo => "Esri World Topo",

            BaseTile::UsgsBasemap => "USGS Basemap",
            BaseTile::UsgsImageryOnly => "USGS Imagery Only",
            BaseTile::UsgsImageryTopo => "USGS Imagery Topo",
            BaseTile::UsgsShadedRelief => "USGS Shaded Relief",

            BaseTile::NaipUsdaConusPrime => "NAIP USDA CONUS Prime",

            BaseTile::OpenTopoMap => "OpenTopoMap",
            BaseTile::MtbMapCzEurope => "MTBMap.cz Europe",
            BaseTile::MichelinOsm => "Michelin OSM",
            BaseTile::CycleOsm => "CycleOSM",

            BaseTile::OpenSeaMapBaseChart => "OpenSeaMap Base Chart",
            BaseTile::OpenSeaMapSeamarks => "OpenSeaMap Seamarks",

            BaseTile::PolandOrtofotoStd => "Poland Ortofoto Standard",

            BaseTile::BasemapDeRasterFarbe => "basemap.de Raster Farbe",
            BaseTile::BasemapDeRasterGrau => "basemap.de Raster Grau",

            BaseTile::CanadaTransportation => "Canada Transportation",
            BaseTile::CanadaToporama => "Canada Toporama",

            BaseTile::GrgGoogleRoadOnlyOverlay => "GRG Google Road Only Overlay",
            BaseTile::GrgGoogleTerrainShadingOverlay => "GRG Google Terrain Shading Overlay",
            BaseTile::GrgWaymarkedTrailsCycleRoutesOverlay => {
                "GRG WaymarkedTrails Cycle Routes Overlay"
            }

            BaseTile::FemaNfhlFloodHazardZones => "FEMA NFHL Flood Hazard Zones",
        };

        write!(f, "{s}")
    }
}

pub fn build_tile_layer(
    tile: BaseTile,
    messenger: Option<impl Messenger + 'static>,
    tile_cache_dir: Option<&Path>,
    tile_cache_limit: TileCacheLimit,
) -> Result<RasterTileLayer, UiError> {
    #[cfg(target_arch = "wasm32")]
    let _ = (tile_cache_dir, tile_cache_limit);
    match tile {
        BaseTile::Osm => {
            let mut builder = RasterTileLayerBuilder::new_osm();
            #[cfg(not(target_arch = "wasm32"))]
            {
                builder = builder.with_image_cache_limit_bytes(decoded_image_cache_limit());
                if let Some(cache_dir) = tile_cache_dir {
                    builder = builder.with_cache_controller(BoundedTileCache::new(
                        cache_dir,
                        tile_cache_limit.bytes(),
                        Some(Box::new(
                            galileo::layer::data_provider::remove_parameters_modifier,
                        )),
                    )?);
                }
            }
            if let Some(messenger) = messenger {
                builder = builder.with_messenger(messenger);
            }
            let mut layer = builder.build()?;

            layer.set_fade_in_duration(web_time::Duration::ZERO);

            Ok(layer)
        }

        _ => {
            let mut builder = RasterTileLayerBuilder::new_rest(move |&index: &TileIndex| {
                tile.tile_url(index.z as u8, index.x as u32, index.y as u32)
            });
            #[cfg(not(target_arch = "wasm32"))]
            {
                builder = builder.with_image_cache_limit_bytes(decoded_image_cache_limit());
                if let Some(cache_dir) = tile_cache_dir {
                    builder = builder.with_cache_controller(BoundedTileCache::new(
                        cache_dir,
                        tile_cache_limit.bytes(),
                        Some(Box::new(
                            galileo::layer::data_provider::remove_parameters_modifier,
                        )),
                    )?);
                }
            }

            if let Some(messenger) = messenger {
                builder = builder.with_messenger(messenger);
            }

            let mut layer = builder.build()?;
            layer.set_fade_in_duration(web_time::Duration::ZERO);

            Ok(layer)
        }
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
    tile_cache_dir: Option<&std::path::Path>,
    tile_cache_limit: TileCacheLimit,
) -> Result<BaseTile, UiError> {
    let layer = build_tile_layer(
        tile,
        Some(map_state.messenger()),
        tile_cache_dir,
        tile_cache_limit,
    )?;

    {
        let mut map = map_state.map_mut();
        let layers = map.layers_mut();

        if !layers.is_empty() {
            layers.remove(0);
        }

        layers.insert(0, layer);

        map.redraw();
    }

    map_state.request_redraw();

    Ok(tile)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn switch_local_base_layer(
    map_state: &mut galileo_egui::EguiMapState,
    source: &LocalTileSource,
) -> Result<(), UiError> {
    let loader = LocalRasterLoader::open(source).map_err(|error| {
        galileo::error::GalileoError::Configuration(format!("Unable to open local tiles: {error}"))
    })?;
    let mut layer = RasterTileLayerBuilder::new_with_loader(loader)
        .with_image_cache_limit_bytes(decoded_image_cache_limit())
        .with_messenger(map_state.messenger())
        .build()?;
    layer.set_fade_in_duration(web_time::Duration::ZERO);

    let mut map = map_state.map_mut();
    let layers = map.layers_mut();
    if !layers.is_empty() {
        layers.remove(0);
    }
    layers.insert(0, layer);
    map.redraw();
    drop(map);
    map_state.request_redraw();
    Ok(())
}

#[cfg(target_arch = "wasm32")]
pub fn switch_local_base_layer(
    _map_state: &mut galileo_egui::EguiMapState,
    _source: &LocalTileSource,
) -> Result<(), UiError> {
    Err(galileo::error::GalileoError::Configuration(
        "Local tiles are unavailable in the web build".to_owned(),
    )
    .into())
}

#[cfg(not(target_arch = "wasm32"))]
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
            LocalTileFormat::Directory => Ok(Self::Directory(DirectoryLoader {
                root: source.path.clone(),
            })),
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
        let bytes = match self {
            Self::Mbtiles(loader) => loader.tile(index)?,
            Self::Pmtiles(loader) => loader.tile(index)?,
            Self::Directory(loader) => loader.tile(index)?,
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

#[cfg(not(target_arch = "wasm32"))]
struct MbtilesLoader {
    connection: std::sync::Mutex<rusqlite::Connection>,
    xyz_rows: bool,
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
        Ok(Self {
            connection: std::sync::Mutex::new(connection),
            xyz_rows: scheme.eq_ignore_ascii_case("xyz"),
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
        self.connection
            .lock()
            .map_err(|_| galileo::error::GalileoError::IO)?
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
}

#[cfg(not(target_arch = "wasm32"))]
struct PmtilesLoader {
    archive: std::sync::Mutex<pmtiles2::PMTiles<std::fs::File>>,
    compression: pmtiles2::Compression,
}

#[cfg(not(target_arch = "wasm32"))]
impl PmtilesLoader {
    fn open(path: &str) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
        let archive = pmtiles2::PMTiles::from_reader(file).map_err(|error| error.to_string())?;
        if !matches!(
            archive.tile_type,
            pmtiles2::TileType::Png
                | pmtiles2::TileType::Jpeg
                | pmtiles2::TileType::WebP
                | pmtiles2::TileType::AVIF
        ) {
            return Err(format!(
                "PMTiles contains {:?} vector tiles; a raster archive is required",
                archive.tile_type
            ));
        }
        let compression = archive.tile_compression;
        Ok(Self {
            archive: std::sync::Mutex::new(archive),
            compression,
        })
    }

    fn tile(&self, index: TileIndex) -> Result<Vec<u8>, galileo::error::GalileoError> {
        let bytes = self
            .archive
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
struct DirectoryLoader {
    root: String,
}

#[cfg(not(target_arch = "wasm32"))]
impl DirectoryLoader {
    fn tile(&self, index: TileIndex) -> Result<Vec<u8>, galileo::error::GalileoError> {
        #[cfg(target_os = "android")]
        if self.root.starts_with("content://") {
            return felrax_core::platform::invite_io::read_xyz_tile(
                &self.root,
                index.z as u32,
                index.x as u32,
                index.y as u32,
            )
            .map_err(galileo::error::GalileoError::FsIo)?
            .ok_or(galileo::error::GalileoError::NotFound);
        }

        for extension in ["png", "jpg", "jpeg", "webp"] {
            let path = Path::new(&self.root)
                .join(index.z.to_string())
                .join(index.x.to_string())
                .join(format!("{}.{}", index.y, extension));
            match std::fs::read(path) {
                Ok(bytes) => return Ok(bytes),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(galileo::error::GalileoError::NotFound)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod local_tests {
    use super::*;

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

        let loader = DirectoryLoader {
            root: root.to_string_lossy().into_owned(),
        };
        assert_eq!(loader.tile(TileIndex::new(4, 5, 3)).unwrap(), vec![7, 8, 9]);
        std::fs::remove_dir_all(root).unwrap();
    }
}

const fn xyz(template: &'static str) -> TileEndpoint {
    TileEndpoint::Xyz {
        template,
        server_parts: &[],
    }
}

const fn xyz_parts(template: &'static str, server_parts: &'static [&'static str]) -> TileEndpoint {
    TileEndpoint::Xyz {
        template,
        server_parts,
    }
}

const fn quad(template: &'static str) -> TileEndpoint {
    TileEndpoint::QuadKey { template }
}

const fn wms(
    base_url: &'static str,
    version: &'static str,
    layers: &'static str,
    crs: &'static str,
    format: &'static str,
    transparent: bool,
    extra_params: &'static str,
) -> TileEndpoint {
    TileEndpoint::Wms {
        base_url,
        version,
        layers,
        crs,
        format,
        transparent,
        extra_params,
    }
}

fn expand_template(template: &str, server_parts: &[&str], z: u8, x: u32, y: u32) -> String {
    let server_part = if server_parts.is_empty() {
        ""
    } else {
        let idx = ((x as usize) + (y as usize) + (z as usize)) % server_parts.len();
        server_parts[idx]
    };

    template
        .replace("{$serverpart}", server_part)
        .replace("{$z}", &z.to_string())
        .replace("{$x}", &x.to_string())
        .replace("{$y}", &y.to_string())
}

fn quadkey(z: u8, x: u32, y: u32) -> String {
    let mut key = String::with_capacity(z as usize);

    for i in (1..=z).rev() {
        let mut digit = 0;
        let mask = 1_u32 << (i - 1);

        if (x & mask) != 0 {
            digit += 1;
        }

        if (y & mask) != 0 {
            digit += 2;
        }

        key.push(char::from(b'0' + digit));
    }

    key
}

fn wms_url(
    base_url: &str,
    version: &str,
    layers: &str,
    crs: &str,
    format: &str,
    transparent: bool,
    extra_params: &str,
    z: u8,
    x: u32,
    y: u32,
) -> String {
    let (min_x, min_y, max_x, max_y) = if version == "1.3.0" && crs == "EPSG:4326" {
        let (west, south, east, north) = tile_bounds_lon_lat(z, x, y);

        (south, west, north, east)
    } else if crs == "EPSG:4326" {
        tile_bounds_lon_lat(z, x, y)
    } else {
        tile_bounds_web_mercator(z, x, y)
    };

    let join = if base_url.ends_with('?') || base_url.ends_with('&') {
        ""
    } else {
        "&"
    };

    let crs_key = if version == "1.1.1" { "SRS" } else { "CRS" };
    let transparent = if transparent { "TRUE" } else { "FALSE" };
    let extra = if extra_params.is_empty() {
        String::new()
    } else {
        format!("&{extra_params}")
    };

    format!(
        "{base_url}{join}SERVICE=WMS&REQUEST=GetMap&VERSION={version}&LAYERS={layers}&STYLES=&FORMAT={format}&TRANSPARENT={transparent}&WIDTH=256&HEIGHT=256&{crs_key}={crs}&BBOX={min_x},{min_y},{max_x},{max_y}{extra}"
    )
}

fn tile_bounds_lon_lat(z: u8, x: u32, y: u32) -> (f64, f64, f64, f64) {
    fn lon(x: f64, n: f64) -> f64 {
        x / n * 360.0 - 180.0
    }

    fn lat(y: f64, n: f64) -> f64 {
        let v = std::f64::consts::PI * (1.0 - 2.0 * y / n);
        v.sinh().atan().to_degrees()
    }

    let n = 2_f64.powi(i32::from(z));

    let west = lon(f64::from(x), n);
    let east = lon(f64::from(x + 1), n);
    let north = lat(f64::from(y), n);
    let south = lat(f64::from(y + 1), n);

    (west, south, east, north)
}

fn tile_bounds_web_mercator(z: u8, x: u32, y: u32) -> (f64, f64, f64, f64) {
    const ORIGIN_SHIFT: f64 = 20_037_508.342_789_244;

    let n = 2_f64.powi(i32::from(z));
    let tile_size = (ORIGIN_SHIFT * 2.0) / n;

    let min_x = -ORIGIN_SHIFT + f64::from(x) * tile_size;
    let max_x = -ORIGIN_SHIFT + f64::from(x + 1) * tile_size;
    let max_y = ORIGIN_SHIFT - f64::from(y) * tile_size;
    let min_y = ORIGIN_SHIFT - f64::from(y + 1) * tile_size;

    (min_x, min_y, max_x, max_y)
}
