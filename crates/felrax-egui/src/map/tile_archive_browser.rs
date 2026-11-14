use super::{MAX_TILE_PAYLOAD_BYTES, line_rule, openfreemap_style, polygon_rule};
use crate::UiError;
use bytes::Bytes;
use futures::io::{AsyncRead, AsyncSeek, SeekFrom};
use galileo::{
    Messenger,
    error::GalileoError,
    layer::{
        RasterTileLayer,
        raster_tile_layer::{RasterTileLayerBuilder, RasterTileLoader},
        vector_tile_layer::{
            VectorTileLayer, VectorTileLayerBuilder,
            style::{StyleRule, VectorTilePointSymbol, VectorTileSymbol},
            tile_provider::{
                VectorTileProvider,
                loader::{TileLoadError, VectorTileLoader},
            },
        },
    },
    platform::{
        PlatformService,
        web::{vt_processor::WebWorkerVtProcessor, web_workers::WebWorkerService},
    },
    tile_schema::{TileIndex, TileSchemaBuilder},
};
use galileo_mvt::MvtTile;
use std::{
    io::{self, Read},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
};

pub(super) enum BrowserPmtilesLayer {
    Raster(RasterTileLayer),
    Vector(VectorTileLayer),
}

struct ArchiveDescriptor {
    id: String,
    size: u64,
    tile_type: pmtiles2::TileType,
    min_zoom: u32,
    max_zoom: u32,
}

impl ArchiveDescriptor {
    fn from_source(source: &crate::map::LocalTileSource) -> Result<Self, UiError> {
        let (identity, query) = source
            .path
            .strip_prefix("felrax-idb://")
            .and_then(|path| path.split_once('?'))
            .ok_or_else(|| config_error("Browser PMTiles archive has invalid storage metadata."))?;
        let id = identity
            .split('/')
            .next()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| config_error("Browser PMTiles archive has no storage ID."))?;
        let values = query
            .split('&')
            .filter_map(|part| part.split_once('='))
            .collect::<std::collections::HashMap<_, _>>();
        let read_u64 = |name: &str| {
            values
                .get(name)
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or_else(|| config_error("Browser PMTiles archive metadata is incomplete."))
        };
        if values.get("storage") != Some(&"chunks") {
            return Err(config_error(
                "Browser PMTiles archive is not stored in encrypted chunks.",
            ));
        }
        let size = read_u64("size")?;
        let tile_type = match read_u64("tile_type")? {
            1 => pmtiles2::TileType::Mvt,
            2 => pmtiles2::TileType::Png,
            3 => pmtiles2::TileType::Jpeg,
            4 => pmtiles2::TileType::WebP,
            5 => pmtiles2::TileType::AVIF,
            _ => {
                return Err(config_error(
                    "Browser PMTiles archive has an unsupported tile type.",
                ));
            }
        };
        let min_zoom = read_u64("min_zoom")?
            .try_into()
            .map_err(|_| config_error("Browser PMTiles minimum zoom is invalid."))?;
        let max_zoom = read_u64("max_zoom")?
            .try_into()
            .map_err(|_| config_error("Browser PMTiles maximum zoom is invalid."))?;
        if min_zoom > max_zoom || max_zoom > 30 {
            return Err(config_error(
                "Browser PMTiles archive has invalid zoom limits.",
            ));
        }
        Ok(Self {
            id: id.to_owned(),
            size,
            tile_type,
            min_zoom,
            max_zoom,
        })
    }
}

#[derive(Clone)]
struct BrowserPmtilesArchive {
    id: String,
    size: u64,
    tile_type: pmtiles2::TileType,
    archive: Arc<futures::lock::Mutex<Option<pmtiles2::PMTiles<BrowserArchiveReader>>>>,
}

impl BrowserPmtilesArchive {
    fn new(descriptor: &ArchiveDescriptor) -> Self {
        Self {
            id: descriptor.id.clone(),
            size: descriptor.size,
            tile_type: descriptor.tile_type,
            archive: Arc::new(futures::lock::Mutex::new(None)),
        }
    }

    async fn tile(
        &self,
        index: TileIndex,
    ) -> Result<(Option<Vec<u8>>, pmtiles2::Compression), String> {
        let mut archive = self.archive.lock().await;
        if archive.is_none() {
            let reader = BrowserArchiveReader::new(self.id.clone(), self.size);
            let parsed = pmtiles2::PMTiles::from_async_reader(reader)
                .await
                .map_err(|error| format!("Cannot open PMTiles archive: {error}"))?;
            if parsed.tile_type != self.tile_type {
                return Err(
                    "PMTiles tile type does not match the imported archive metadata.".to_owned(),
                );
            }
            *archive = Some(parsed);
        }
        let archive = archive
            .as_mut()
            .ok_or_else(|| "PMTiles archive initialization failed".to_owned())?;
        let compression = archive.tile_compression;
        let tile = archive
            .get_tile_async(index.x as u64, index.y as u64, index.z as u8)
            .await
            .map_err(|error| format!("PMTiles tile read failed: {error}"))?;
        Ok((tile, compression))
    }
}

pub(super) fn build_layer(
    source: &crate::map::LocalTileSource,
    messenger: impl Messenger + 'static,
) -> Result<BrowserPmtilesLayer, UiError> {
    let descriptor = ArchiveDescriptor::from_source(source)?;
    let archive = BrowserPmtilesArchive::new(&descriptor);
    let tile_size = if descriptor.tile_type == pmtiles2::TileType::Mvt {
        512
    } else {
        256
    };
    let schema = TileSchemaBuilder::web_mercator(descriptor.min_zoom..=descriptor.max_zoom)
        .rect_tile_size(tile_size)
        .build()
        .map_err(|error| config_error(&error.to_string()))?;

    if descriptor.tile_type == pmtiles2::TileType::Mvt {
        let provider = VectorTileProvider::new(
            Arc::new(BrowserPmtilesVectorLoader { archive }),
            Arc::new(WebWorkerVtProcessor::new(
                schema.clone(),
                WebWorkerService::instance(),
            )),
        );
        let mut style = openfreemap_style(false);
        let mut polygon = polygon_rule("", "#D8D4CD");
        polygon.layer_name = None;
        let mut line = line_rule("", "#777166", 1.5);
        line.layer_name = None;
        style.rules.extend([
            polygon,
            line,
            StyleRule {
                symbol: VectorTileSymbol::Point(VectorTilePointSymbol {
                    size: 5.0.into(),
                    color: galileo::Color::from_hex("#28618C").into(),
                }),
                ..Default::default()
            },
        ]);
        let layer = VectorTileLayerBuilder::new_with_provider(provider)
            .with_tile_schema(schema)
            .with_style(style)
            .with_messenger(messenger)
            .with_fade_in_duration(web_time::Duration::ZERO)
            .build()?;
        Ok(BrowserPmtilesLayer::Vector(layer))
    } else {
        let mut layer =
            RasterTileLayerBuilder::new_with_loader(BrowserPmtilesRasterLoader { archive })
                .with_tile_schema(schema)
                .with_messenger(messenger)
                .build()?;
        layer.set_fade_in_duration(web_time::Duration::ZERO);
        Ok(BrowserPmtilesLayer::Raster(layer))
    }
}

struct BrowserPmtilesRasterLoader {
    archive: BrowserPmtilesArchive,
}

#[async_trait::async_trait(?Send)]
impl RasterTileLoader for BrowserPmtilesRasterLoader {
    async fn load(
        &self,
        index: TileIndex,
    ) -> Result<galileo::decoded_image::DecodedImage, GalileoError> {
        let (bytes, compression) = self
            .archive
            .tile(index)
            .await
            .map_err(GalileoError::Generic)?;
        let bytes = bytes.ok_or(GalileoError::NotFound)?;
        let bytes = decompress_tile(compression, bytes).map_err(GalileoError::Generic)?;
        galileo::platform::instance()
            .decode_tile_image(Bytes::from(bytes))
            .await
    }
}

struct BrowserPmtilesVectorLoader {
    archive: BrowserPmtilesArchive,
}

#[async_trait::async_trait(?Send)]
impl VectorTileLoader for BrowserPmtilesVectorLoader {
    async fn load(&self, index: TileIndex) -> Result<MvtTile, TileLoadError> {
        let (bytes, compression) = self.archive.tile(index).await.map_err(|error| {
            log::warn!("Cannot read local vector tile {index:?}: {error}");
            TileLoadError::Decoding
        })?;
        let bytes = bytes.ok_or(TileLoadError::DoesNotExist)?;
        let bytes = decompress_tile(compression, bytes).map_err(|error| {
            log::warn!("Cannot decompress local vector tile {index:?}: {error}");
            TileLoadError::Decoding
        })?;
        MvtTile::decode(Bytes::from(bytes), false).map_err(|error| {
            log::warn!("Cannot decode local vector tile {index:?}: {error}");
            TileLoadError::Decoding
        })
    }
}

fn decompress_tile(compression: pmtiles2::Compression, bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if bytes.len() > MAX_TILE_PAYLOAD_BYTES {
        return Err("PMTiles payload exceeds the 8 MiB tile limit".to_owned());
    }
    let mut input = io::Cursor::new(bytes);
    let mut decoder = pmtiles2::util::decompress(compression, &mut input)
        .map_err(|error| format!("PMTiles decompression failed: {error}"))?;
    let mut output = Vec::new();
    decoder
        .by_ref()
        .take(MAX_TILE_PAYLOAD_BYTES as u64 + 1)
        .read_to_end(&mut output)
        .map_err(|error| format!("PMTiles decompression failed: {error}"))?;
    if output.len() > MAX_TILE_PAYLOAD_BYTES {
        return Err("Decompressed PMTiles payload exceeds the 8 MiB tile limit".to_owned());
    }
    Ok(output)
}

struct PendingRange {
    offset: u64,
    waker: Waker,
}

struct RangeReadState {
    pending: Option<PendingRange>,
    result: Option<RangeReadResult>,
}

struct RangeReadResult {
    offset: u64,
    result: Result<Vec<u8>, String>,
}

struct BrowserArchiveReader {
    id: String,
    size: u64,
    position: u64,
    state: Arc<Mutex<RangeReadState>>,
}

impl BrowserArchiveReader {
    fn new(id: String, size: u64) -> Self {
        Self {
            id,
            size,
            position: 0,
            state: Arc::new(Mutex::new(RangeReadState {
                pending: None,
                result: None,
            })),
        }
    }
}

impl AsyncRead for BrowserArchiveReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        output: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        if output.is_empty() || self.position >= self.size {
            return Poll::Ready(Ok(0));
        }
        let length = output
            .len()
            .min((self.size - self.position) as usize)
            .min(64 * 1024 * 1024) as u32;
        let offset = self.position;
        let state = self.state.clone();
        let mut state_guard = state
            .lock()
            .map_err(|_| io::Error::other("PMTiles range state lock was poisoned"))?;
        if let Some(result) = state_guard.result.take()
            && result.offset == offset
        {
            drop(state_guard);
            let bytes = result.result.map_err(io::Error::other)?;
            let copied = bytes.len().min(output.len());
            output[..copied].copy_from_slice(&bytes[..copied]);
            self.position = self.position.saturating_add(copied as u64);
            return Poll::Ready(Ok(copied));
        }
        if let Some(pending) = state_guard.pending.as_mut() {
            pending.waker = cx.waker().clone();
            return Poll::Pending;
        }
        let id = self.id.clone();
        let size = self.size;
        state_guard.pending = Some(PendingRange {
            offset,
            waker: cx.waker().clone(),
        });
        drop(state_guard);
        wasm_bindgen_futures::spawn_local(async move {
            let result = felrax_core::platform::web_store::read_tile_archive_range(
                &id, size, offset, length,
            )
            .await;
            if let Ok(mut state) = state.lock() {
                let pending = state.pending.take();
                let waker = pending.as_ref().map(|pending| pending.waker.clone());
                if let Some(pending) = pending {
                    state.result = Some(RangeReadResult {
                        offset: pending.offset,
                        result,
                    });
                }
                if let Some(waker) = waker {
                    waker.wake();
                }
            }
        });
        Poll::Pending
    }
}

impl AsyncSeek for BrowserArchiveReader {
    fn poll_seek(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        position: SeekFrom,
    ) -> Poll<io::Result<u64>> {
        let target = match position {
            SeekFrom::Start(offset) => i128::from(offset),
            SeekFrom::Current(offset) => i128::from(self.position) + i128::from(offset),
            SeekFrom::End(offset) => i128::from(self.size) + i128::from(offset),
        };
        if target < 0 {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot seek before the beginning of PMTiles archive",
            )));
        }
        self.position = target as u64;
        Poll::Ready(Ok(self.position))
    }
}

fn config_error(message: &str) -> UiError {
    galileo::error::GalileoError::Configuration(message.to_owned()).into()
}
