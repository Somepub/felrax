use super::{imagery, mesh};
use crate::map::tiles::cache::BoundedTileCache;
use galileo::layer::data_provider::PersistentCacheController;
use galileo::{
    layer::scene_layer::{SceneLayer, SceneModel, ScenePose, TerrainGrid, TerrainTile},
    tile_schema::TileIndex,
};
use galileo_types::{
    cartesian::{CartesianPoint2d, Rect},
    geo::Crs,
};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};
use tokio::sync::Semaphore;

const R: f64 = 6_378_137.0;
static CACHE_PATH: OnceLock<PathBuf> = OnceLock::new();

pub(super) fn configure_cache(path: &Path) {
    let _ = CACHE_PATH.set(path.to_path_buf());
}

async fn fetch(url: &str) -> Result<Vec<u8>, String> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    static LIMIT: Semaphore = Semaphore::const_new(6);
    static CACHE: OnceLock<Option<BoundedTileCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        std::env::var_os("FELRAX_SCENE_CACHE")
            .map(PathBuf::from)
            .or_else(|| CACHE_PATH.get().cloned())
            .and_then(|path| {
                BoundedTileCache::new(
                    &path,
                    Some(256 * 1024 * 1024),
                    Duration::from_secs(7 * 86400),
                )
                .ok()
            })
    });
    if let Some(bytes) = cache.as_ref().and_then(|cache| cache.get(url)) {
        return Ok(bytes.to_vec());
    }
    let _permit = LIMIT.acquire().await.map_err(|e| e.to_string())?;
    let client = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("Felrax/0.1 (+https://felrax.app; info@felrax.app)")
            .timeout(std::time::Duration::from_secs(25))
            .build()
            .expect("HTTP client")
    });
    let result = async {
        let response = client.get(url).send().await.map_err(|e| e.to_string())?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        let mut response = response.error_for_status().map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            if data.len() + chunk.len() > 8 * 1024 * 1024 {
                return Err("tile too large".into());
            }
            data.extend_from_slice(&chunk);
        }
        Ok::<_, String>(data)
    }
    .await;
    let data = match result {
        Ok(data) => data,
        Err(error) => {
            return cache
                .as_ref()
                .and_then(|cache| cache.get_stale(url))
                .map(|bytes| bytes.to_vec())
                .ok_or(error);
        }
    };
    if !data.is_empty()
        && let Some(cache) = cache
    {
        let bytes = bytes::Bytes::copy_from_slice(&data);
        if let Err(error) = cache.insert(url, &bytes) {
            log::debug!("Scene cache write: {error}");
        }
    }
    Ok(data)
}

fn png(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
    if w != 256 || h != 256 {
        return Err("expected a 256 pixel tile".into());
    }
    image::load_from_memory(bytes)
        .map(|i| i.to_rgba8())
        .map_err(|e| e.to_string())
}

fn elevation_grid(bounds: Rect, pixels: &image::RgbaImage) -> Result<TerrainGrid, String> {
    let scale = (bounds.center().y() / R).cosh();
    let mut heights = Vec::with_capacity(33 * 33);
    for row in 0..=32 {
        for col in 0..=32 {
            let p = pixels
                .get_pixel((col * 255 / 32).min(255), (row * 255 / 32).min(255))
                .0;
            let height =
                f64::from(p[0]) * 256.0 + f64::from(p[1]) + f64::from(p[2]) / 256.0 - 32768.0;
            heights.push((height * scale) as f32);
        }
    }
    TerrainGrid::new(bounds, 33, 33, heights).map_err(|e| e.to_string())
}

pub(super) async fn load(
    index: TileIndex,
    bounds: Rect,
    source: Option<&imagery::ImagerySource>,
) -> Result<SceneLayer, String> {
    let (z, x, y) = (index.z, index.x, index.y);
    let terrain_url =
        format!("https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png");
    let (terrain, texture) =
        tokio::join!(fetch(&terrain_url), imagery::load(source, index, bounds));
    let (terrain, texture) = (terrain?, texture?);
    tokio::task::spawn_blocking(move || assemble_ground(bounds, &terrain, texture))
        .await
        .map_err(|e| e.to_string())?
}

fn assemble_ground(
    bounds: Rect,
    terrain: &[u8],
    texture: imagery::Texture,
) -> Result<SceneLayer, String> {
    let grid = if terrain.is_empty() {
        TerrainGrid::new(bounds, 33, 33, vec![0.0; 33 * 33]).map_err(|error| error.to_string())?
    } else {
        elevation_grid(bounds, &png(terrain)?)?
    };
    let scene = SceneLayer::new(Crs::EPSG3857);
    let tile = TerrainTile::new(grid, texture.image)
        .with_texture_region(texture.region)
        .map_err(|error| error.to_string())?;
    scene.set_terrain(vec![tile]);
    Ok(scene)
}

pub(super) async fn load_models(
    index: TileIndex,
    bounds: Rect,
    grid: TerrainGrid,
) -> Result<Vec<(u64, SceneModel, ScenePose)>, String> {
    let (z, x, y) = (index.z, index.x, index.y);
    let url = format!("https://tiles.openfreemap.org/planet/latest/{z}/{x}/{y}.pbf");
    let vectors = fetch(&url).await?;
    if vectors.is_empty() {
        return Ok(Vec::new());
    }
    tokio::task::spawn_blocking(move || build_models(bounds, &grid, &vectors, z >= 14))
        .await
        .map_err(|e| e.to_string())?
}

fn build_models(
    bounds: Rect,
    grid: &TerrainGrid,
    vectors: &[u8],
    include_vegetation: bool,
) -> Result<Vec<(u64, SceneModel, ScenePose)>, String> {
    let tile = galileo_mvt::MvtTile::decode(bytes::Bytes::copy_from_slice(vectors), true)
        .map_err(|e| e.to_string())?;
    let origin = ScenePose {
        position: [bounds.x_min(), bounds.y_max(), 0.0],
        roll: 0.0,
        pitch: 0.0,
        yaw: 0.0,
    };
    mesh::build(&tile, bounds, grid, include_vegetation)
        .into_iter()
        .enumerate()
        .filter(|(_, (vertices, indices, _))| !vertices.is_empty() && !indices.is_empty())
        .map(|(id, (vertices, indices, color))| {
            SceneModel::new(vertices, indices, color)
                .map(|model| (id as u64, model, origin))
                .map_err(|e| e.to_string())
        })
        .collect()
}

#[cfg(test)]
use galileo::decoded_image::DecodedImage;
#[cfg(test)]
use galileo_types::cartesian::Size;
#[cfg(test)]
use std::sync::Arc;

#[cfg(test)]
fn assemble(
    bounds: Rect,
    terrain: &[u8],
    imagery: &[u8],
    vectors: Option<&[u8]>,
) -> Result<SceneLayer, String> {
    let grid = elevation_grid(bounds, &png(terrain)?)?;
    let image = png(imagery)?;
    let texture =
        DecodedImage::from_raw(image.into_raw(), Size::new(256, 256)).map_err(|e| e.to_string())?;
    let scene = SceneLayer::new(Crs::EPSG3857);
    if let Some(vectors) = vectors {
        for (id, model, pose) in build_models(bounds, &grid, vectors, true)? {
            scene
                .set_model(id, Arc::new(model), pose)
                .map_err(|e| e.to_string())?;
        }
    }
    scene.set_terrain(vec![TerrainTile::new(grid, Arc::new(texture))]);
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::mesh;
    use super::{assemble, elevation_grid, png};
    use galileo_types::cartesian::Rect;
    #[test]
    fn real_tallinn_tile_decodes_and_builds() {
        let terrain = include_bytes!("../../../tests/fixtures/terrain/elevation.png");
        let imagery = include_bytes!("../../../tests/fixtures/terrain/imagery.png");
        let vectors = include_bytes!("../../../tests/fixtures/terrain/vector.pbf");
        let bounds = galileo::tile_schema::TileSchemaBuilder::web_mercator(14..=14)
            .build()
            .unwrap()
            .tile_bbox(galileo::tile_schema::WrappingTileIndex::new(9318, 4808, 14))
            .unwrap();
        let tile = galileo_mvt::MvtTile::decode(bytes::Bytes::from_static(vectors), true).unwrap();
        let grid = elevation_grid(bounds, &png(terrain).unwrap()).unwrap();
        let meshes = mesh::build(&tile, bounds, &grid, true);
        assert!(!meshes[0].0.is_empty(), "building roofs");
        assert!(!meshes[1].0.is_empty(), "building walls");
        assert!(!meshes[2].0.is_empty(), "forest trees");
        assert!(mesh::build(&tile, bounds, &grid, false)[2].0.is_empty());
        assemble(bounds, terrain, imagery, Some(vectors)).unwrap();
    }
    #[test]
    #[ignore = "requires a GPU or software Vulkan adapter"]
    fn renders_real_tallinn_terrain() {
        use galileo::{Color, MapBuilder, MapDimension, render::WgpuRenderer};
        use galileo_types::{cartesian::Size, latlon};
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let terrain = include_bytes!("../../../tests/fixtures/terrain/elevation.png");
                let imagery = include_bytes!("../../../tests/fixtures/terrain/imagery.png");
                let vectors = include_bytes!("../../../tests/fixtures/terrain/vector.pbf");
                let bounds = galileo::tile_schema::TileSchemaBuilder::web_mercator(14..=14)
                    .build()
                    .unwrap()
                    .tile_bbox(galileo::tile_schema::WrappingTileIndex::new(9318, 4808, 14))
                    .unwrap();
                let scene = assemble(bounds, terrain, imagery, Some(vectors)).unwrap();
                let mut map = MapBuilder::default()
                    .with_position(latlon!(59.437, 24.745))
                    .with_resolution(3.0)
                    .with_layer(scene)
                    .build();
                map.set_view(
                    map.view()
                        .with_dimension(MapDimension::ThreeD)
                        .with_rotation(0.7, 0.0),
                );
                map.set_size(Size::new(800.0, 600.0));
                let mut renderer = WgpuRenderer::new_with_texture_rt(Size::new(800, 600))
                    .await
                    .unwrap();
                renderer.set_background(Color::BLACK);
                renderer.render(&map).unwrap();
                let pixels = renderer.get_image().await.unwrap();
                assert!(
                    pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|p| p[..3] == [171, 183, 197])
                );
                if let Some(path) = std::env::var_os("FELRAX_SCENE_PREVIEW_PNG") {
                    image::save_buffer(path, &pixels, 800, 600, image::ColorType::Rgba8).unwrap();
                }
                let start = std::time::Instant::now();
                for _ in 0..30 {
                    renderer.render(&map).unwrap();
                }
                renderer.get_image().await.unwrap();
                eprintln!(
                    "30 Tallinn scene frames including GPU readback: {:?}",
                    start.elapsed()
                );
            });
    }

    #[tokio::test]
    #[ignore = "requires access to elevation, OpenStreetMap and OpenFreeMap"]
    async fn loads_live_tallinn_tile() {
        use galileo::{MapBuilder, layer::raster_tile_layer::RasterTileLayerBuilder};

        let index = galileo::tile_schema::TileIndex::new(9318, 4808, 14);
        let bounds = galileo::tile_schema::TileSchemaBuilder::web_mercator(14..=14)
            .build()
            .unwrap()
            .tile_bbox(index.into_wrapping())
            .unwrap();
        let map = MapBuilder::default()
            .with_layer(RasterTileLayerBuilder::new_osm().build().unwrap())
            .build();
        let imagery = super::super::imagery::selected_source(&map).unwrap();
        let scene = super::load(index, bounds, Some(&imagery)).await.unwrap();
        let grid = scene.terrain_surface().unwrap().grids()[0].clone();
        let models = super::load_models(index, bounds, grid).await.unwrap();
        assert!(models.iter().any(|(id, _, _)| *id == 0));
    }

    #[test]
    fn terrarium_decodes_and_scales() {
        let pixels = image::RgbaImage::from_pixel(256, 256, image::Rgba([128, 42, 128, 255]));
        let grid = elevation_grid(Rect::new(0.0, 0.0, 100.0, 100.0), &pixels).unwrap();
        assert!((grid.elevation_at(50.0, 50.0).unwrap() - 42.5).abs() < 0.01);
        assert!(png(b"bad image").is_err());
    }
}
