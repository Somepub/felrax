use super::{
    LocalTileFormat, LocalTileSource, MAX_TILE_PAYLOAD_BYTES, decoded_image_cache_limit,
    ensure_local_tile_format_enabled, local_tile_reader_count, vector_archive::LocalVectorLoader,
};
use bytes::Bytes;
use galileo::{
    error::GalileoError,
    layer::{
        RasterTileLayer,
        raster_tile_layer::{RasterTileLayerBuilder, RasterTileLoader},
        vector_tile_layer::VectorTileLayer,
    },
    platform::PlatformService,
    tile_schema::{TileIndex, TileSchemaBuilder},
};
use galileo_types::cartesian::Rect;
use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

#[cfg(target_os = "android")]
use crate::platform::invite_io::{read_xyz_tile, read_xyz_tile_metadata};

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
        Raster(Box<RasterTileLayer>),
        Vector(Box<VectorTileLayer>),
    }
    let layer = match loader {
        LocalRasterLoader::Mbtiles(loader) if loader.is_vector => LocalBaseLayer::Vector(Box::new(
            LocalVectorLoader::Mbtiles(loader).layer(map_state.messenger())?,
        )),
        LocalRasterLoader::Pmtiles(loader) if loader.is_vector => LocalBaseLayer::Vector(Box::new(
            LocalVectorLoader::Pmtiles(loader).layer(map_state.messenger())?,
        )),
        LocalRasterLoader::Directory(loader) if loader.is_vector => LocalBaseLayer::Vector(
            Box::new(LocalVectorLoader::Directory(loader).layer(map_state.messenger())?),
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
            LocalBaseLayer::Raster(Box::new(layer))
        }
    };

    let mut map = map_state.map_mut();
    let layers = map.layers_mut();
    super::remove_base_layers(layers, previous_layer_count);
    match layer {
        LocalBaseLayer::Raster(layer) => {
            layers.insert(0, *layer);
        }
        LocalBaseLayer::Vector(layer) => {
            layers.insert(0, *layer);
        }
    }
    crate::map::terrain_scene::refresh_terrain_imagery(&mut map);
    map.redraw();
    drop(map);
    map_state.request_redraw();
    Ok(())
}

#[derive(Clone)]
enum LocalRasterLoader {
    Mbtiles(MbtilesLoader),
    Pmtiles(PmtilesLoader),
    Directory(DirectoryLoader),
}

impl LocalRasterLoader {
    fn open(source: &LocalTileSource) -> Result<Self, String> {
        match source.format {
            LocalTileFormat::Mbtiles => MbtilesLoader::open(&source.path).map(Self::Mbtiles),
            LocalTileFormat::Pmtiles => PmtilesLoader::open(&source.path).map(Self::Pmtiles),
            LocalTileFormat::Directory => DirectoryLoader::open(&source.path).map(Self::Directory),
        }
    }
}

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

#[derive(Clone)]
pub(super) struct MbtilesLoader {
    pub(super) connection: Arc<std::sync::Mutex<rusqlite::Connection>>,
    connections: Arc<Vec<Arc<std::sync::Mutex<rusqlite::Connection>>>>,
    next_connection: Arc<AtomicUsize>,
    pub(super) xyz_rows: bool,
    pub(super) is_vector: bool,
    pub(super) min_zoom: u32,
    pub(super) max_zoom: u32,
}

impl MbtilesLoader {
    pub(super) fn open(path: &str) -> Result<Self, String> {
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

    pub(super) fn tile(&self, index: TileIndex) -> Result<Vec<u8>, galileo::error::GalileoError> {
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

#[derive(Clone)]
pub(super) struct PmtilesLoader {
    pub(super) archive: Arc<std::sync::Mutex<pmtiles2::PMTiles<std::fs::File>>>,
    archives: Arc<Vec<Arc<std::sync::Mutex<pmtiles2::PMTiles<std::fs::File>>>>>,
    next_archive: Arc<AtomicUsize>,
    compression: pmtiles2::Compression,
    pub(super) is_vector: bool,
    pub(super) min_zoom: u32,
    pub(super) max_zoom: u32,
}

impl PmtilesLoader {
    pub(super) fn open(path: &str) -> Result<Self, String> {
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

    pub(super) fn tile(&self, index: TileIndex) -> Result<Vec<u8>, galileo::error::GalileoError> {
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

#[derive(Clone)]
pub(super) struct DirectoryLoader {
    root: String,
    is_vector: bool,
    pub(super) min_zoom: u32,
    pub(super) max_zoom: u32,
    pub(super) tile_bounds: Option<Rect>,
}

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

    pub(super) fn tile(&self, index: TileIndex) -> Result<Vec<u8>, galileo::error::GalileoError> {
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

fn parse_xyz_bounds(bounds: &str) -> Option<Rect> {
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
    (x_min < x_max && y_min < y_max).then(|| Rect::new(x_min, y_min, x_max, y_max))
}

#[derive(Clone, Copy)]
struct XyzTileCoverage {
    zoom: u32,
    min_x: u32,
    max_x: u32,
    min_y: u32,
    max_y: u32,
}

impl XyzTileCoverage {
    fn projected_bounds(self) -> Rect {
        const WORLD: f64 = 20_037_508.342_789_244;
        let tile_span = (WORLD * 2.0) / (1_u64 << self.zoom) as f64;
        Rect::new(
            -WORLD + f64::from(self.min_x) * tile_span,
            WORLD - (f64::from(self.max_y) + 1.0) * tile_span,
            -WORLD + (f64::from(self.max_x) + 1.0) * tile_span,
            WORLD - f64::from(self.min_y) * tile_span,
        )
    }
}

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

#[cfg(test)]
mod tests {
    use super::{DirectoryLoader, MbtilesLoader, PmtilesLoader, TileIndex};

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
