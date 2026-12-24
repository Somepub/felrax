//! Native vector archives use the online map renderer, with fallback styles for custom layers.

use super::{
    MAX_TILE_PAYLOAD_BYTES,
    native_local::{DirectoryLoader, MbtilesLoader, PmtilesLoader},
    online::{line_rule, openfreemap_style, polygon_rule},
};
use crate::map::vector_tiles::{MapTileProcessor, TileWork, prepare_map_data, worker_permit};
use bytes::Bytes;
use flate2::read::MultiGzDecoder;
use galileo::{
    Messenger,
    error::GalileoError,
    layer::vector_tile_layer::{
        VectorTileLayer, VectorTileLayerBuilder,
        style::{StyleRule, VectorTilePointSymbol, VectorTileStyle, VectorTileSymbol},
        tile_provider::{
            VectorTileProvider,
            loader::{TileLoadError, VectorTileLoader},
        },
    },
    tile_schema::{TileIndex, TileSchemaBuilder},
};
use galileo_mvt::MvtTile;
use std::{io::Read, sync::Arc};

#[derive(Clone)]
pub(super) enum LocalVectorLoader {
    Mbtiles(MbtilesLoader),
    Pmtiles(PmtilesLoader),
    Directory(DirectoryLoader),
}

impl LocalVectorLoader {
    pub(super) fn layer(
        self,
        messenger: impl Messenger + 'static,
    ) -> Result<VectorTileLayer, GalileoError> {
        let (min_zoom, max_zoom) = match &self {
            Self::Mbtiles(loader) => (loader.min_zoom, loader.max_zoom),
            Self::Pmtiles(loader) => (loader.min_zoom, loader.max_zoom),
            Self::Directory(loader) => (loader.min_zoom, loader.max_zoom),
        };
        let tile_bounds = match &self {
            Self::Directory(loader) => loader.tile_bounds,
            _ => None,
        };
        let mut schema_builder =
            TileSchemaBuilder::web_mercator(min_zoom..=max_zoom).rect_tile_size(512);
        if let Some(bounds) = tile_bounds {
            schema_builder = schema_builder.tile_bounds(bounds);
        }
        let schema = schema_builder
            .build()
            .map_err(|error| GalileoError::Configuration(error.to_string()))?;
        let provider = VectorTileProvider::new(
            Arc::new(self),
            Arc::new(MapTileProcessor::new(schema.clone())),
        );
        VectorTileLayerBuilder::new_with_provider(provider)
            .with_tile_schema(schema)
            .with_style(Self::style())
            .with_messenger(messenger)
            .with_fade_in_duration(web_time::Duration::ZERO)
            .build()
    }

    fn style() -> VectorTileStyle {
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
        style
    }

    fn tile(&self, index: TileIndex) -> Result<Vec<u8>, GalileoError> {
        match self {
            Self::Mbtiles(loader) => loader.tile(index),
            Self::Pmtiles(loader) => loader.tile(index),
            Self::Directory(loader) => loader.tile(index),
        }
    }

    fn decode_vector(bytes: Vec<u8>, zoom: u32) -> Result<MvtTile, String> {
        if bytes.len() > MAX_TILE_PAYLOAD_BYTES {
            return Err("local vector tile exceeds size limit".to_owned());
        }
        let bytes = if bytes.starts_with(&[0x1f, 0x8b]) {
            let mut decoded = Vec::new();
            MultiGzDecoder::new(bytes.as_slice())
                .take(MAX_TILE_PAYLOAD_BYTES as u64 + 1)
                .read_to_end(&mut decoded)
                .map_err(|error| format!("Cannot decompress local vector tile: {error}"))?;
            if decoded.len() > MAX_TILE_PAYLOAD_BYTES {
                return Err("Decompressed local vector tile exceeds size limit".to_owned());
            }
            decoded
        } else {
            bytes
        };
        let mut tile = MvtTile::decode(Bytes::from(bytes), false)
            .map_err(|error| format!("Cannot decode local vector tile: {error}"))?;
        let mut custom_layers = tile
            .layers
            .extract_if(.., |layer| {
                !matches!(
                    layer.name.as_str(),
                    "aerodrome_label"
                        | "aeroway"
                        | "boundary"
                        | "building"
                        | "housenumber"
                        | "landcover"
                        | "landuse"
                        | "mountain_peak"
                        | "park"
                        | "place"
                        | "poi"
                        | "transportation"
                        | "transportation_name"
                        | "water"
                        | "water_name"
                        | "waterway"
                )
            })
            .collect::<Vec<_>>();
        prepare_map_data(&mut tile, zoom);
        tile.layers.append(&mut custom_layers);
        Ok(tile)
    }
}

#[async_trait::async_trait]
impl VectorTileLoader for LocalVectorLoader {
    async fn load(&self, index: TileIndex) -> Result<MvtTile, TileLoadError> {
        let _work = TileWork::new();
        let _permit = worker_permit().await.map_err(|_| TileLoadError::Decoding)?;
        let loader = self.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = _permit;
            let bytes = loader.tile(index).map_err(|error| match error {
                GalileoError::NotFound => TileLoadError::DoesNotExist,
                error => {
                    log::warn!("Cannot read local vector tile {index:?}: {error}");
                    TileLoadError::Decoding
                }
            })?;
            Self::decode_vector(bytes, index.z).map_err(|error| {
                log::warn!("Invalid local vector tile {index:?}: {error}");
                TileLoadError::Decoding
            })
        })
        .await
        .map_err(|_| TileLoadError::Decoding)?
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LocalVectorLoader, MAX_TILE_PAYLOAD_BYTES, MbtilesLoader, PmtilesLoader, TileIndex,
        TileSchemaBuilder, VectorTileLoader,
    };
    use std::io::Write;

    const WATER_TILE: &[u8] = &[
        26, 55, 120, 2, 10, 5, 119, 97, 116, 101, 114, 40, 128, 32, 26, 5, 99, 108, 97, 115, 115,
        34, 7, 10, 5, 111, 99, 101, 97, 110, 18, 25, 24, 3, 34, 15, 9, 128, 65, 127, 26, 0, 128,
        66, 255, 65, 0, 0, 255, 65, 15, 8, 1, 18, 2, 0, 0,
    ];

    #[test]
    fn vector_tiles_decode_raw_and_gzip() {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(WATER_TILE).unwrap();
        for bytes in [WATER_TILE.to_vec(), encoder.finish().unwrap()] {
            let tile = LocalVectorLoader::decode_vector(bytes, 14).unwrap();
            assert_eq!(tile.layers.len(), 1);
            assert_eq!(tile.layers[0].name, "water");
            assert_eq!(tile.layers[0].features.len(), 1);
        }
    }

    #[test]
    fn vector_tiles_reject_invalid_and_oversized_gzip() {
        assert!(LocalVectorLoader::decode_vector(vec![0x1f, 0x8b, 0], 14).is_err());
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder
            .write_all(&vec![0; MAX_TILE_PAYLOAD_BYTES + 1])
            .unwrap();
        assert!(LocalVectorLoader::decode_vector(encoder.finish().unwrap(), 14).is_err());
    }

    #[test]
    fn custom_vector_layers_are_preserved_and_drawn() {
        use galileo::{
            layer::vector_tile_layer::tile_provider::VtProcessor,
            render::render_bundle::RenderBundle,
        };

        let mut bytes = WATER_TILE.to_vec();
        bytes[6..11].copy_from_slice(b"other");
        let tile = LocalVectorLoader::decode_vector(bytes, 10).unwrap();
        assert_eq!(tile.layers[0].name, "other");
        let schema = TileSchemaBuilder::web_mercator(0..=14)
            .rect_tile_size(512)
            .build()
            .unwrap();
        let mut bundle = RenderBundle::default();
        VtProcessor::prepare(
            &tile,
            &mut bundle,
            TileIndex::new(0, 0, 10),
            &LocalVectorLoader::style(),
            &schema,
        )
        .unwrap();
        assert!(bundle.world_vertex_count() > 0);
    }

    #[tokio::test]
    async fn pmtiles_vector_tiles_are_detected_and_loaded() {
        let path = std::env::temp_dir().join(format!("felrax-{}.pmtiles", uuid::Uuid::new_v4()));
        let mut archive =
            pmtiles2::PMTiles::new(pmtiles2::TileType::Mvt, pmtiles2::Compression::GZip);
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(WATER_TILE).unwrap();
        archive
            .add_tile(pmtiles2::util::tile_id(2, 1, 1), encoder.finish().unwrap())
            .unwrap();
        archive
            .to_writer(&mut std::fs::File::create(&path).unwrap())
            .unwrap();
        let loader = PmtilesLoader::open(path.to_str().unwrap()).unwrap();
        assert!(loader.is_vector);
        let tile =
            VectorTileLoader::load(&LocalVectorLoader::Pmtiles(loader), TileIndex::new(1, 1, 2))
                .await;
        assert!(tile.is_ok());
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    #[ignore = "set FELRAX_TEST_PMTILES to a local vector PMTiles archive"]
    async fn local_pmtiles_archive_builds_render_geometry() {
        use galileo::{
            layer::vector_tile_layer::tile_provider::VtProcessor,
            render::render_bundle::RenderBundle,
        };

        let path = std::env::var("FELRAX_TEST_PMTILES").unwrap();
        let loader = PmtilesLoader::open(&path).unwrap();
        assert!(loader.is_vector);
        let (lat, lon) = {
            let archive = loader.archive.lock().unwrap();
            (archive.center_latitude, archive.center_longitude)
        };
        let schema = TileSchemaBuilder::web_mercator(loader.min_zoom..=loader.max_zoom)
            .rect_tile_size(512)
            .build()
            .unwrap();
        for zoom in [
            loader.min_zoom,
            (loader.min_zoom + loader.max_zoom) / 2,
            loader.max_zoom.saturating_sub(3),
            loader.max_zoom,
        ] {
            let n = (1_u64 << zoom) as f64;
            let x = ((lon + 180.0) / 360.0 * n).floor() as i32;
            let y = ((1.0 - lat.to_radians().tan().asinh() / std::f64::consts::PI) / 2.0 * n)
                .floor() as i32;
            let index = TileIndex::new(x, y, zoom);
            let started = std::time::Instant::now();
            let tile =
                match VectorTileLoader::load(&LocalVectorLoader::Pmtiles(loader.clone()), index)
                    .await
                {
                    Ok(tile) => tile,
                    Err(_) => panic!("Cannot load PMTiles vector tile {index:?}"),
                };
            let mut bundle = RenderBundle::default();
            VtProcessor::prepare(
                &tile,
                &mut bundle,
                index,
                &LocalVectorLoader::style(),
                &schema,
            )
            .unwrap();
            assert!(bundle.world_vertex_count() > 0);
            println!(
                "{index:?}: {:?}, {} render vertices in {:?}",
                tile.layers
                    .iter()
                    .map(|layer| layer.name.as_str())
                    .collect::<Vec<_>>(),
                bundle.world_vertex_count(),
                started.elapsed()
            );
        }
    }

    #[tokio::test]
    #[ignore = "set FELRAX_TEST_MBTILES to a local OpenMapTiles vector MBTiles archive"]
    async fn local_vector_archive_builds_render_geometry() {
        use crate::text::init_fonts;
        use galileo::{
            layer::vector_tile_layer::tile_provider::VtProcessor,
            render::render_bundle::RenderBundle,
        };

        init_fonts();
        let path = std::env::var("FELRAX_TEST_MBTILES").unwrap();
        let loader = MbtilesLoader::open(&path).unwrap();
        assert!(loader.is_vector);
        let schema = TileSchemaBuilder::web_mercator(loader.min_zoom..=loader.max_zoom)
            .rect_tile_size(512)
            .build()
            .unwrap();
        let style = LocalVectorLoader::style();
        for zoom in [0, 6, 10, 12, 14] {
            let (x, row) = loader
                .connection
                .lock()
                .unwrap()
                .query_row(
                    "SELECT tile_column, tile_row FROM tiles WHERE zoom_level = ?1 LIMIT 1",
                    [zoom],
                    |row| Ok((row.get::<_, i32>(0)?, row.get::<_, i32>(1)?)),
                )
                .unwrap();
            let y = if loader.xyz_rows {
                row
            } else {
                (1 << zoom) - 1 - row
            };
            let index = TileIndex::new(x, y, zoom as u32);
            let tile =
                match VectorTileLoader::load(&LocalVectorLoader::Mbtiles(loader.clone()), index)
                    .await
                {
                    Ok(tile) => tile,
                    Err(_) => panic!("Cannot load vector tile {index:?}"),
                };
            let mut bundle = RenderBundle::default();
            VtProcessor::prepare(&tile, &mut bundle, index, &style, &schema).unwrap();
            assert!(bundle.world_vertex_count() > 0, "No geometry for {index:?}");
            println!(
                "{index:?}: {} layers, {} render vertices",
                tile.layers.len(),
                bundle.world_vertex_count()
            );
        }
    }
}
