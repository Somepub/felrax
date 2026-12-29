use std::{sync::Arc, time::Duration};

use bytes::Bytes;
use galileo::{
    Color, MapBuilder, MapDimension,
    decoded_image::DecodedImage,
    layer::{
        scene_layer::{SceneLayer, TerrainGrid, TerrainTile},
        vector_tile_layer::{
            VectorTileLayerBuilder,
            tile_provider::{
                VectorTileProvider,
                loader::{TileLoadError, VectorTileLoader},
            },
        },
    },
    render::WgpuRenderer,
    tile_schema::{TileIndex, TileSchemaBuilder, WrappingTileIndex},
};
use galileo_mvt::MvtTile;
use galileo_types::{
    cartesian::{CartesianPoint2d, Point2, Size},
    geo::Crs,
};

use crate::map::{tiles::openfreemap_style, vector_tiles::MapTileProcessor};

struct FixtureLoader;

#[async_trait::async_trait]
impl VectorTileLoader for FixtureLoader {
    async fn load(&self, index: TileIndex) -> Result<MvtTile, TileLoadError> {
        if index != TileIndex::new(9318, 4808, 14) {
            return Err(TileLoadError::DoesNotExist);
        }
        let bytes =
            Bytes::from_static(include_bytes!("../../../tests/fixtures/terrain/vector.pbf"));
        MvtTile::decode(bytes, true).map_err(|_| TileLoadError::Decoding)
    }
}

#[test]
#[ignore = "requires a GPU or software Vulkan adapter"]
fn renders_tallinn_vector_styles_on_terrain() {
    crate::text::init_fonts();
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let schema = TileSchemaBuilder::web_mercator(0..=14)
                .rect_tile_size(512)
                .build()
                .unwrap();
            let bounds = schema
                .tile_bbox(WrappingTileIndex::new(9318, 4808, 14))
                .unwrap();
            let provider = VectorTileProvider::new(
                Arc::new(FixtureLoader),
                Arc::new(MapTileProcessor::new(schema.clone())),
            );
            let vector = VectorTileLayerBuilder::new_with_provider(provider.clone())
                .with_tile_schema(schema)
                .with_style(openfreemap_style(false))
                .build()
                .unwrap();
            let scene = SceneLayer::new(Crs::EPSG3857);
            let heights = (0..33)
                .flat_map(|row| (0..33).map(move |col| (row * col) as f32 * 0.12))
                .collect();
            let grid = TerrainGrid::new(bounds, 33, 33, heights).unwrap();
            let image = DecodedImage::from_raw(vec![255; 4], Size::new(1, 1)).unwrap();
            scene.set_terrain(vec![TerrainTile::new(grid, Arc::new(image))]);
            scene.set_terrain_visible(false);
            let mut map = MapBuilder::default()
                .with_projected_position(Point2::new(bounds.center().x(), bounds.center().y()))
                .with_resolution(3.0)
                .with_layer(vector)
                .with_layer(scene.clone())
                .build();
            map.set_view(
                map.view()
                    .with_dimension(MapDimension::ThreeD)
                    .with_rotation(0.7, 0.0),
            );
            map.set_size(Size::new(640.0, 480.0));
            let mut renderer = WgpuRenderer::new_with_texture_rt(Size::new(640, 480))
                .await
                .unwrap();
            renderer.set_background(Color::BLACK);
            let mut pixels = Vec::new();
            for _ in 0..100 {
                map.load_layers();
                tokio::time::sleep(Duration::from_millis(50)).await;
                renderer.render(&map).unwrap();
                pixels = renderer.get_image().await.unwrap();
                if pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[0] > 100 && p[0] < 195 && p[1] > p[0] && p[2] > p[1])
                {
                    break;
                }
            }
            assert!(
                provider
                    .get_mvt_tile(TileIndex::new(9318, 4808, 14))
                    .is_some(),
                "fixture did not load"
            );
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[0] > 100 && p[0] < 195 && p[1] > p[0] && p[2] > p[1]),
                "vector styling did not render"
            );
            if let Some(path) = std::env::var_os("FELRAX_VECTOR_PREVIEW_PNG") {
                image::save_buffer(path, &pixels, 640, 480, image::ColorType::Rgba8).unwrap();
            }
            let grid = TerrainGrid::new(bounds, 2, 2, vec![0.0; 4]).unwrap();
            let image = DecodedImage::from_raw(vec![255; 4], Size::new(1, 1)).unwrap();
            scene.set_terrain(vec![TerrainTile::new(grid, Arc::new(image))]);
            renderer.render(&map).unwrap();
            let flat = renderer.get_image().await.unwrap();
            assert!(pixels != flat, "terrain must affect vector projection");

            scene.set_terrain_visible(true);
            let set_overlay = |pixel: [u8; 4]| {
                let grid = TerrainGrid::new(bounds, 2, 2, vec![0.0; 4]).unwrap();
                let image = DecodedImage::from_raw(pixel.to_vec(), Size::new(1, 1)).unwrap();
                scene.set_terrain(vec![TerrainTile::new(grid, Arc::new(image))]);
            };
            set_overlay([0, 0, 0, 0]);
            renderer.render(&map).unwrap();
            let transparent = renderer.get_image().await.unwrap();
            assert!(
                flat == transparent,
                "transparent overlay must preserve the base"
            );
            set_overlay([255, 0, 0, 128]);
            renderer.render(&map).unwrap();
            let overlay = renderer.get_image().await.unwrap();
            assert!(flat != overlay, "raster overlay must be composited");
        });
}
