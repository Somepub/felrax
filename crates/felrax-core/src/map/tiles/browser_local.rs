use super::{
    BrowserTileArchiveDescriptor, LocalTileFormat, LocalTileSource, MAX_BROWSER_MBTILES_BYTES,
    MAX_BROWSER_PMTILES_BYTES, MAX_TILE_PAYLOAD_BYTES, browser_archive,
    ensure_local_tile_format_enabled,
};
use crate::platform::web_store::load;
use bytes::Bytes;
use galileo::{
    error::GalileoError,
    layer::raster_tile_layer::{RasterTileLayerBuilder, RasterTileLoader},
    platform::PlatformService,
    tile_schema::TileIndex,
};
use std::io::Read;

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
            browser_archive::BrowserPmtilesLayer::Vector(layer) => layers.insert(0, *layer),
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

struct BrowserLocalRasterLoader {
    record_key: String,
    format: LocalTileFormat,
    archive: futures::lock::Mutex<Option<BrowserTileArchive>>,
}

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
