//! Tile HTTP loading for map rendering.

use super::{BaseTile, MAX_TILE_PAYLOAD_BYTES, cache::BoundedTileCache};
use crate::map::vector_tiles::{TileWork, prepare_map_data, worker_permit};
use crate::{
    map::source_import::set_source_error,
    profile::{OnlineMapSource, RemoteTileRequest, TileCacheLimit},
};
use bytes::{Bytes, BytesMut};
use galileo::{
    decoded_image::DecodedImage,
    error::GalileoError,
    layer::{
        data_provider::PersistentCacheController,
        raster_tile_layer::RasterTileLoader,
        vector_tile_layer::tile_provider::loader::{TileLoadError, VectorTileLoader},
    },
    platform::PlatformService,
    tile_schema::TileIndex,
};
use galileo_mvt::MvtTile;
use galileo_types::cartesian::Size;
use std::{path::Path, sync::LazyLock, time::Duration};
use tokio::sync::Semaphore;

static DOWNLOADS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(8));
const FELRAX_MAP_USER_AGENT: &str = concat!(
    "Felrax/",
    env!("CARGO_PKG_VERSION"),
    " (+https://felrax.app; info@felrax.app)"
);

pub(super) struct HttpTileLoader {
    tile: BaseTile,
    custom: Option<OnlineMapSource>,
    client: reqwest::Client,
    cache: Option<BoundedTileCache>,
}

impl HttpTileLoader {
    pub(super) fn new(
        tile: BaseTile,
        cache_dir: Option<&Path>,
        limit: TileCacheLimit,
    ) -> Result<Self, GalileoError> {
        let client = galileo::platform::native::http_client_builder(FELRAX_MAP_USER_AGENT)?
            .https_only(true)
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()
            .map_err(|error| GalileoError::Configuration(error.to_string()))?;
        let cache = cache_dir
            .map(|root| BoundedTileCache::new(root, limit.bytes(), tile.refresh_interval()))
            .transpose()?;
        Ok(Self {
            tile,
            custom: None,
            client,
            cache,
        })
    }

    pub(super) fn custom(
        source: OnlineMapSource,
        cache_dir: Option<&Path>,
        limit: TileCacheLimit,
    ) -> Result<Self, GalileoError> {
        let mut loader = Self::new(BaseTile::Custom(source.id), None, limit)?;
        loader.client = galileo::platform::native::http_client_builder(FELRAX_MAP_USER_AGENT)?
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 3
                    || !matches!(attempt.url().scheme(), "http" | "https")
                {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
            .build()
            .map_err(|e| GalileoError::Configuration(e.to_string()))?;
        loader.cache = cache_dir
            .map(|root| {
                BoundedTileCache::new(
                    root,
                    limit.bytes(),
                    Duration::from_secs(source.effective_cache_seconds()),
                )
                .map(|cache| cache.namespace(&format!("custom/{}", source.id)))
            })
            .transpose()?;
        loader.custom = Some(source);
        Ok(loader)
    }

    async fn composite(
        &self,
        source: &OnlineMapSource,
        index: TileIndex,
    ) -> Result<DecodedImage, GalileoError> {
        let mut images = Vec::new();
        let mut total_bytes = 0usize;
        let mut urls = Vec::new();
        for layer in &source.layers {
            if index.z < layer.min_zoom as u32
                || index.z > layer.max_zoom as u32
                || layer.opacity == 0.0
            {
                continue;
            }
            let url = layer
                .tile_url(index.z as u8, index.x as u32, index.y as u32)
                .map_err(GalileoError::Configuration)?;
            let bytes = self.bytes(&url).await?;
            total_bytes = total_bytes.saturating_add(bytes.len());
            if total_bytes > 16 * 1024 * 1024 {
                return Err(GalileoError::Generic(
                    "Composite tile exceeds 16 MB.".into(),
                ));
            }
            let geographic =
                matches!(&layer.request, RemoteTileRequest::Wms { crs, .. } if crs != "EPSG:3857");
            images.push((bytes, layer.opacity, geographic));
            urls.push(url);
        }
        let size = source.layers[0].tile_size;
        let result = tokio::task::spawn_blocking(move || {
            let mut output = image::RgbaImage::new(size, size);
            for (bytes, opacity, geographic) in images {
                let reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
                    .with_guessed_format()
                    .map_err(|_| GalileoError::ImageDecode)?;
                let (width, height) = reader
                    .into_dimensions()
                    .map_err(|_| GalileoError::ImageDecode)?;
                if width > 2048 || height > 2048 {
                    return Err(GalileoError::ImageDecode);
                }
                let decoded = image::load_from_memory(&bytes)
                    .map_err(|_| GalileoError::ImageDecode)?
                    .into_rgba8();
                let mut decoded = image::imageops::resize(
                    &decoded,
                    size,
                    size,
                    image::imageops::FilterType::Triangle,
                );
                if geographic {
                    decoded = reproject_geographic_tile(&decoded, index.z, index.y as u32);
                }
                for pixel in decoded.pixels_mut() {
                    pixel.0[3] = (pixel.0[3] as f32 * opacity).round() as u8;
                }
                for (target, source) in output.pixels_mut().zip(decoded.pixels()) {
                    let alpha = source.0[3] as u32;
                    let previous = target.0[3] as u32;
                    let denominator = alpha * 255 + previous * (255 - alpha);
                    if denominator == 0 {
                        continue;
                    }
                    for channel in 0..3 {
                        let value = source.0[channel] as u32 * alpha * 255
                            + target.0[channel] as u32 * previous * (255 - alpha);
                        target.0[channel] = ((value + denominator / 2) / denominator) as u8;
                    }
                    target.0[3] = ((denominator + 127) / 255) as u8;
                }
            }
            DecodedImage::from_raw(output.into_raw(), Size::new(size, size))
        })
        .await
        .map_err(|_| GalileoError::ImageDecode)?;
        if result.is_err() {
            for url in urls {
                self.discard(&url);
            }
        }
        result
    }

    async fn download(&self, url: &str) -> Result<Bytes, GalileoError> {
        let _permit = DOWNLOADS
            .acquire()
            .await
            .map_err(|error| GalileoError::Generic(error.to_string()))?;
        let mut response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|error| {
                let error = error.without_url();
                log::warn!("Map tile request failed: {error}");
                error
            })?
            .error_for_status()
            .map_err(|error| {
                let error = error.without_url();
                log::warn!("Map tile server returned an error: {error}");
                error
            })?;
        if response
            .content_length()
            .is_some_and(|length| length > MAX_TILE_PAYLOAD_BYTES as u64)
        {
            return Err(GalileoError::Generic(
                "tile response exceeds size limit".into(),
            ));
        }
        let mut bytes = BytesMut::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| {
            let error = error.without_url();
            log::warn!("Map tile response read failed: {error}");
            error
        })? {
            if bytes.len().saturating_add(chunk.len()) > MAX_TILE_PAYLOAD_BYTES {
                return Err(GalileoError::Generic(
                    "tile response exceeds size limit".into(),
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes.freeze())
    }

    async fn bytes(&self, url: &str) -> Result<Bytes, GalileoError> {
        if let Some(bytes) = self.cache.as_ref().and_then(|cache| cache.get(url)) {
            return Ok(bytes);
        }
        match self.download(url).await {
            Ok(bytes) => {
                if let Some(cache) = &self.cache
                    && let Err(error) = cache.insert(url, &bytes)
                {
                    log::warn!("Failed to cache map tile: {error}");
                }
                Ok(bytes)
            }
            Err(error) => {
                if let Some(bytes) = self.cache.as_ref().and_then(|cache| cache.get_stale(url)) {
                    log::debug!("Using cached map tile after refresh failed: {error}");
                    return Ok(bytes);
                }
                Err(error)
            }
        }
    }

    fn discard(&self, url: &str) {
        if let Some(cache) = &self.cache {
            cache.remove(url);
        }
    }
}

fn reproject_geographic_tile(image: &image::RgbaImage, z: u32, tile_y: u32) -> image::RgbaImage {
    let size = image.height();
    let n = (1u32 << z) as f64;
    let latitude = |fraction: f64| {
        (std::f64::consts::PI * (1.0 - 2.0 * fraction))
            .sinh()
            .atan()
            .to_degrees()
    };
    let north = latitude(tile_y as f64 / n);
    let south = latitude((tile_y + 1) as f64 / n);
    let rows: Vec<_> = (0..size)
        .map(|y| {
            let lat = latitude((tile_y as f64 + (y as f64 + 0.5) / size as f64) / n);
            let row =
                ((north - lat) / (north - south) * size as f64 - 0.5).clamp(0.0, (size - 1) as f64);
            let low = row.floor() as u32;
            (low, (low + 1).min(size - 1), row - low as f64)
        })
        .collect();
    image::RgbaImage::from_fn(image.width(), size, |x, y| {
        let (low, high, blend) = rows[y as usize];
        let a = image.get_pixel(x, low);
        let b = image.get_pixel(x, high);
        image::Rgba(std::array::from_fn(|channel| {
            (a.0[channel] as f64 * (1.0 - blend) + b.0[channel] as f64 * blend).round() as u8
        }))
    })
}

#[async_trait::async_trait]
impl RasterTileLoader for HttpTileLoader {
    async fn load(&self, index: TileIndex) -> Result<DecodedImage, GalileoError> {
        let _work = TileWork::new();
        if let Some(source) = &self.custom {
            let result = self.composite(source, index).await;
            set_source_error(
                source.id,
                result.as_ref().err().map(|error| {
                    format!("Map tile failed: {error}. Check the URL and server access.")
                }),
            );
            return result;
        }
        let url = self
            .tile
            .tile_url(index.z as u8, index.x as u32, index.y as u32);
        let bytes = self.bytes(&url).await?;
        let decoded = galileo::platform::instance().decode_tile_image(bytes).await;
        if decoded.is_err() {
            self.discard(&url);
        }
        decoded
    }
}

#[async_trait::async_trait]
impl VectorTileLoader for HttpTileLoader {
    async fn load(&self, index: TileIndex) -> Result<MvtTile, TileLoadError> {
        let _work = TileWork::new();
        let url = self
            .tile
            .tile_url(index.z as u8, index.x as u32, index.y as u32);
        let bytes = self.bytes(&url).await.map_err(|_| TileLoadError::Network)?;
        let _permit = worker_permit().await.map_err(|_| TileLoadError::Decoding)?;
        let decoded = tokio::task::spawn_blocking(move || {
            let _permit = _permit;
            let mut tile = MvtTile::decode(bytes, false)?;
            prepare_map_data(&mut tile, index.z);
            Ok::<_, galileo_mvt::error::GalileoMvtError>(tile)
        })
        .await
        .map_err(|_| TileLoadError::Decoding)?;
        decoded.map_err(|error| {
            self.discard(&url);
            log::warn!("Invalid map vector tile: {error}");
            TileLoadError::Decoding
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BaseTile, DecodedImage, HttpTileLoader, RasterTileLoader, Size, TileCacheLimit, TileIndex,
        VectorTileLoader, reproject_geographic_tile,
    };
    use crate::map::tiles::online::openfreemap_style;
    use crate::text::init_fonts;

    #[test]
    fn geographic_wms_rows_are_warped_to_web_mercator() {
        let image =
            image::RgbaImage::from_fn(256, 256, |_, row| image::Rgba([row as u8, 0, 0, 255]));
        let warped = reproject_geographic_tile(&image, 2, 0);
        assert!(warped.get_pixel(128, 128).0[0] < 100);
        assert!(warped.get_pixel(128, 128).0[0] > 70);
        assert_eq!(warped.get_pixel(128, 0).0[0], 0);
        assert!(warped.get_pixel(128, 255).0[0] >= 253);
    }

    #[test]
    fn lan_tiles_composite_and_cache_query_variants() {
        use crate::profile::{OnlineMapSource, RemoteTileLayer, RemoteTileRequest};
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().unwrap();
                let mut request = [0u8; 8192];
                let count = socket.read(&mut request).unwrap();
                let request = std::str::from_utf8(&request[..count]).unwrap();
                assert!(request.contains("Felrax/"));
                let pixel = if request.contains("color=blue") {
                    [0, 0, 255, 255]
                } else {
                    [255, 0, 0, 255]
                };
                let image = image::RgbaImage::from_pixel(1, 1, image::Rgba(pixel));
                let mut output = std::io::Cursor::new(Vec::new());
                image::DynamicImage::ImageRgba8(image)
                    .write_to(&mut output, image::ImageFormat::Png)
                    .unwrap();
                let body = output.into_inner();
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
                socket.write_all(&body).unwrap();
            }
        });
        let root =
            std::env::temp_dir().join(format!("felrax-custom-test-{}", uuid::Uuid::new_v4()));
        let source = OnlineMapSource {
            id: uuid::Uuid::new_v4(),
            name: "LAN composite".into(),
            overlay: false,
            attribution: String::new(),
            attribution_url: String::new(),
            cache_seconds: 86400,
            layers: [("red", 1.0), ("blue", 0.5)]
                .into_iter()
                .map(|(color, opacity)| RemoteTileLayer {
                    request: RemoteTileRequest::Template {
                        url: format!("http://{address}/tiles/{{z}}/{{x}}/{{y}}.png?color={color}"),
                        invert_y: false,
                        server_parts: vec![],
                    },
                    min_zoom: 0,
                    max_zoom: 18,
                    tile_size: 256,
                    opacity,
                })
                .collect(),
        };
        let loader =
            HttpTileLoader::custom(source, Some(&root), TileCacheLimit::Unlimited).unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let first = RasterTileLoader::load(&loader, TileIndex::new(0, 0, 0))
                .await
                .unwrap();
            let expected =
                DecodedImage::from_raw([127, 0, 128, 255].repeat(256 * 256), Size::new(256, 256))
                    .unwrap();
            assert!(first == expected, "Unexpected composite pixel data");
            server.join().unwrap();
            let cached = RasterTileLoader::load(&loader, TileIndex::new(0, 0, 0))
                .await
                .unwrap();
            assert!(
                cached == expected,
                "Cached composite differs from the original"
            );
        });
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "contacts the three public tile services; run explicitly"]
    fn online_sources_decode() {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            for tile in [BaseTile::Osm, BaseTile::NasaGibsTrueColor] {
                let loader = HttpTileLoader::new(tile, None, TileCacheLimit::Unlimited).unwrap();
                let image = RasterTileLoader::load(&loader, TileIndex::new(0, 0, 0))
                    .await
                    .unwrap();
                assert_eq!((image.width(), image.height()), (256, 256));
            }
            let loader =
                HttpTileLoader::new(BaseTile::OpenFreeMap, None, TileCacheLimit::Unlimited)
                    .unwrap();
            let tile = VectorTileLoader::load(&loader, TileIndex::new(0, 0, 0))
                .await
                .unwrap_or_else(|_| panic!("failed to load or decode OpenFreeMap tile"));
            assert!(!tile.layers.is_empty());
            use galileo::layer::vector_tile_layer::tile_provider::{
                VectorTileProvider, processor::VectorTileProcessor,
            };
            use galileo::platform::native::vt_processor::ThreadVtProcessor;
            use std::sync::Arc;
            init_fonts();
            let schema = galileo::tile_schema::TileSchemaBuilder::web_mercator(0..=14)
                .rect_tile_size(512)
                .build()
                .unwrap();
            let processor = Arc::new(ThreadVtProcessor::new(schema));
            let mut provider = VectorTileProvider::new(Arc::new(loader), processor.clone());
            let style = provider.add_style(openfreemap_style(false));
            let bundle = processor
                .process_tile(Arc::new(tile), TileIndex::new(0, 0, 0), style)
                .await
                .unwrap();
            assert!(bundle.world_vertex_count() > 0);
        });
    }
}
