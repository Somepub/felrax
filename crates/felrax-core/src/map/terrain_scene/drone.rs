use galileo::{Color, layer::scene_layer::SceneModel};

const PREVIEW_SCALE: f64 = 32.0;

fn add_box(vertices: &mut Vec<[f64; 3]>, indices: &mut Vec<u32>, center: [f64; 3], half: [f64; 3]) {
    let n = vertices.len() as u32;
    for z in [-1.0, 1.0] {
        for y in [-1.0, 1.0] {
            for x in [-1.0, 1.0] {
                vertices.push([
                    (center[0] + x * half[0]),
                    (center[1] + y * half[1]),
                    (center[2] + z * half[2]),
                ]);
            }
        }
    }
    for i in [
        0, 2, 1, 1, 2, 3, 4, 5, 6, 5, 7, 6, 0, 1, 4, 1, 5, 4, 2, 6, 3, 3, 6, 7, 0, 4, 2, 2, 4, 6,
        1, 3, 5, 3, 7, 5,
    ] {
        indices.push(n + i);
    }
}

fn add_beam(
    vertices: &mut Vec<[f64; 3]>,
    indices: &mut Vec<u32>,
    start: [f64; 3],
    end: [f64; 3],
    width: f64,
    thickness: f64,
) {
    let center = [
        (start[0] + end[0]) * 0.5,
        (start[1] + end[1]) * 0.5,
        start[2],
    ];
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    let (sin, cos) = dy.atan2(dx).sin_cos();
    let first = vertices.len();
    add_box(
        vertices,
        indices,
        center,
        [dx.hypot(dy) * 0.5, width, thickness],
    );
    for vertex in &mut vertices[first..] {
        let x = vertex[0] - center[0];
        let y = vertex[1] - center[1];
        vertex[0] = center[0] + x * cos - y * sin;
        vertex[1] = center[1] + x * sin + y * cos;
    }
}

pub(super) fn drone_models() -> Result<(SceneModel, SceneModel), galileo::error::GalileoError> {
    let (mut body, mut body_indices) = (Vec::new(), Vec::new());
    let (mut detail, mut detail_indices) = (Vec::new(), Vec::new());
    for row in 0..=6 {
        let latitude = -std::f64::consts::FRAC_PI_2 + row as f64 * std::f64::consts::PI / 6.0;
        let (sin_lat, cos_lat) = latitude.sin_cos();
        for col in 0..12 {
            let angle = col as f64 * std::f64::consts::TAU / 12.0;
            let (sin, cos) = angle.sin_cos();
            body.push([1.2 * cos_lat * cos, 0.65 * cos_lat * sin, 0.4 * sin_lat]);
        }
    }
    for row in 0..6 {
        for col in 0..12 {
            let a = row * 12 + col;
            let b = row * 12 + (col + 1) % 12;
            body_indices.extend([a, b, a + 12, b, b + 12, a + 12]);
        }
    }
    add_box(
        &mut detail,
        &mut detail_indices,
        [0.9, 0.0, -0.3],
        [0.3, 0.28, 0.25],
    );
    for x in [-1.75, 1.75] {
        for y in [-1.55, 1.55] {
            add_beam(
                &mut body,
                &mut body_indices,
                [0.0, 0.0, 0.1],
                [x, y, 0.1],
                0.13,
                0.1,
            );
            add_box(
                &mut body,
                &mut body_indices,
                [x, y, 0.35],
                [0.17, 0.17, 0.25],
            );
            let (sin, cos) = if x * y > 0.0 {
                0.6_f64.sin_cos()
            } else {
                (-0.6_f64).sin_cos()
            };
            add_beam(
                &mut detail,
                &mut detail_indices,
                [x - 0.9 * cos, y - 0.9 * sin, 0.6],
                [x + 0.9 * cos, y + 0.9 * sin, 0.6],
                0.1,
                0.045,
            );
        }
    }
    // Enlarge the preview model so it remains visible at neighborhood scale.
    for vertex in body.iter_mut().chain(detail.iter_mut()) {
        for coordinate in vertex {
            *coordinate *= PREVIEW_SCALE;
        }
    }
    Ok((
        SceneModel::new(body, body_indices, Color::rgba(255, 158, 36, 255))?,
        SceneModel::new(detail, detail_indices, Color::rgba(54, 60, 68, 255))?,
    ))
}

#[cfg(test)]
mod tests {
    use super::super::{Entry, TerrainScene, toggle_drone_preview};
    use galileo::{
        MapBuilder, MapDimension,
        decoded_image::DecodedImage,
        layer::scene_layer::{SceneLayer, TerrainGrid, TerrainTile},
        render::WgpuRenderer,
        tile_schema::{TileSchemaBuilder, WrappingTileIndex},
    };
    use galileo_types::{
        cartesian::{CartesianPoint2d, Point2, Size},
        geo::Crs,
    };
    use std::sync::Arc;

    #[test]
    #[ignore = "requires a GPU or software Vulkan adapter"]
    fn renders_and_moves_preview_drone_over_tallinn() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let bounds = TileSchemaBuilder::web_mercator(14..=14)
                    .build()
                    .unwrap()
                    .tile_bbox(WrappingTileIndex::new(9318, 4808, 14))
                    .unwrap();
                let center = bounds.center();
                let scene = SceneLayer::new(Crs::EPSG3857);
                let grid = TerrainGrid::new(bounds, 2, 2, vec![0.0; 4]).unwrap();
                let image =
                    DecodedImage::from_raw(vec![180, 190, 170, 255], Size::new(1, 1)).unwrap();
                scene.set_terrain(vec![TerrainTile::new(grid, Arc::new(image))]);
                let terrain = TerrainScene::new();
                {
                    let mut state = terrain.state.lock();
                    state.entries.insert(
                        galileo::tile_schema::TileIndex::new(9318, 4808, 14),
                        Entry {
                            scene: Some(scene),
                            request: None,
                            models_loaded: true,
                            retry: None,
                            last_seen: std::time::Instant::now(),
                        },
                    );
                    state.active = true;
                    state.update_surface();
                }
                let mut map = MapBuilder::default()
                    .with_projected_position(Point2::new(center.x(), center.y()))
                    .with_resolution(2.0)
                    .with_layer(Arc::new(parking_lot::RwLock::new(terrain)))
                    .build();
                map.set_view(
                    map.view()
                        .with_dimension(MapDimension::ThreeD)
                        .with_rotation(0.7, 0.0),
                );
                map.set_size(Size::new(640.0, 480.0));
                assert!(toggle_drone_preview(&mut map).unwrap());
                let renderer = WgpuRenderer::new_with_texture_rt(Size::new(640, 480))
                    .await
                    .unwrap();
                renderer.render(&map).unwrap();
                let pixels = renderer.get_image().await.unwrap();
                assert!(
                    pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|p| p[0] > 220 && p[1] > 100 && p[1] < 190 && p[2] < 70),
                    "drone body was not visible"
                );
                std::thread::sleep(std::time::Duration::from_millis(70));
                renderer.render(&map).unwrap();
                assert!(
                    pixels != renderer.get_image().await.unwrap(),
                    "drone did not move"
                );
            });
    }
}
