use galileo::{Color, layer::scene_layer::TerrainGrid};
use galileo_mvt::{MvtGeometry, MvtTile, MvtValue};
use galileo_types::{
    ClosedContour, MultiPolygon, Polygon,
    cartesian::{CartesianPoint2d, Rect},
};
use lyon::{
    math::point,
    path::Path,
    tessellation::{
        BuffersBuilder, FillOptions, FillTessellator, FillVertex, FillVertexConstructor,
        VertexBuffers,
    },
};

type Mesh = (Vec<[f64; 3]>, Vec<u32>, Color);
const MAX_TREES: usize = if cfg!(target_os = "android") {
    750
} else {
    3000
};

fn number(value: Option<&MvtValue>) -> Option<f64> {
    let value = value?;
    value
        .as_f64()
        .or_else(|| {
            if let MvtValue::String(s) = value {
                s.parse().ok()
            } else {
                None
            }
        })
        .filter(|n| n.is_finite() && *n >= 0.0 && *n < 1000.0)
}

struct RoofVertex;
impl FillVertexConstructor<[f32; 2]> for RoofVertex {
    fn new_vertex(&mut self, vertex: FillVertex<'_>) -> [f32; 2] {
        let p = vertex.position();
        [p.x, p.y]
    }
}

fn inside(x: f64, y: f64, ring: &[[f64; 2]]) -> bool {
    let mut result = false;
    for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            result = !result;
        }
    }
    result
}

pub(super) fn build(
    tile: &MvtTile,
    bounds: Rect,
    grid: &TerrainGrid,
    include_vegetation: bool,
) -> Vec<Mesh> {
    let mut roofs: Mesh = (Vec::new(), Vec::new(), Color::rgba(171, 183, 197, 255));
    let mut walls: Mesh = (Vec::new(), Vec::new(), Color::rgba(186, 148, 112, 255));
    let mut shaded_walls: Mesh = (Vec::new(), Vec::new(), Color::rgba(132, 103, 79, 255));
    let mut trees: Mesh = (Vec::new(), Vec::new(), Color::rgba(57, 134, 73, 255));
    let scale = ((bounds.y_min() + bounds.y_max()) * 0.5 / 6_378_137.0).cosh();
    for layer in &tile.layers {
        let building = layer.name == "building";
        let vegetation = matches!(layer.name.as_str(), "landcover" | "landuse");
        if vegetation && !include_vegetation {
            continue;
        }
        if !building && !vegetation {
            continue;
        }
        for feature in &layer.features {
            if building
                && feature
                    .properties
                    .get("hide_3d")
                    .is_some_and(|v| v.eq_str("true"))
            {
                continue;
            }
            if vegetation
                && !["wood", "forest"].iter().any(|name| {
                    ["class", "subclass"]
                        .iter()
                        .any(|key| feature.properties.get(*key).is_some_and(|v| v.eq_str(name)))
                })
            {
                continue;
            }
            let MvtGeometry::Polygon(polygons) = &feature.geometry else {
                continue;
            };
            let height = number(feature.properties.get("render_height"))
                .or_else(|| number(feature.properties.get("height")))
                .or_else(|| number(feature.properties.get("building:levels")).map(|v| v * 3.2))
                .unwrap_or(9.0)
                .clamp(2.0, 300.0)
                * scale;
            let min_height = number(feature.properties.get("render_min_height"))
                .unwrap_or(0.0)
                .min(height / scale)
                * scale;
            for polygon in polygons.polygons() {
                let rings: Vec<Vec<[f64; 2]>> = std::iter::once(polygon.outer_contour())
                    .chain(polygon.inner_contours())
                    .map(|ring| {
                        ring.iter_points()
                            .map(|p| {
                                [
                                    f64::from(p.x()).clamp(0.0, 1.0),
                                    f64::from(p.y()).clamp(0.0, 1.0),
                                ]
                            })
                            .collect()
                    })
                    .filter(|r: &Vec<_>| r.len() >= 3)
                    .collect();
                if rings.is_empty() {
                    continue;
                }
                let world = |p: [f64; 2]| {
                    [
                        bounds.x_min() + p[0] * bounds.width(),
                        bounds.y_max() - p[1] * bounds.height(),
                    ]
                };
                let ground = |p: [f64; 2]| {
                    let [x, y] = world(p);
                    f64::from(grid.elevation_at(x, y).unwrap_or(0.0))
                };
                if vegetation {
                    let cells = (bounds.width() / scale / 20.0).ceil().clamp(12.0, 80.0) as usize;
                    let min_x = rings[0].iter().map(|p| p[0]).fold(1.0, f64::min);
                    let max_x = rings[0].iter().map(|p| p[0]).fold(0.0, f64::max);
                    let min_y = rings[0].iter().map(|p| p[1]).fold(1.0, f64::min);
                    let max_y = rings[0].iter().map(|p| p[1]).fold(0.0, f64::max);
                    let range = |min: f64, max: f64| {
                        ((min * cells as f64) as usize).saturating_sub(1)
                            ..((max * cells as f64).ceil() as usize).min(cells)
                    };
                    for row in range(min_y, max_y) {
                        for col in range(min_x, max_x) {
                            if trees.0.len() / 7 >= MAX_TREES {
                                break;
                            }
                            let p = [
                                (col as f64 + 0.35 + ((row * 7 + col * 3) % 7) as f64 / 14.0)
                                    / cells as f64,
                                (row as f64 + 0.5) / cells as f64,
                            ];
                            if !inside(p[0], p[1], &rings[0])
                                || rings.iter().skip(1).any(|r| inside(p[0], p[1], r))
                            {
                                continue;
                            }
                            let [x, y] = world(p);
                            let z = ground(p);
                            let radius = 3.0 * scale;
                            let base = trees.0.len() as u32;
                            for k in 0..6 {
                                let angle = k as f64 * std::f64::consts::TAU / 6.0;
                                trees.0.push([
                                    x - bounds.x_min() + radius * angle.cos(),
                                    y - bounds.y_max() + radius * angle.sin(),
                                    z + 2.0 * scale,
                                ]);
                            }
                            trees.0.push([
                                x - bounds.x_min(),
                                y - bounds.y_max(),
                                z + (6.0 + ((row + col) % 5) as f64) * scale,
                            ]);
                            for k in 0..6 {
                                trees.1.extend([base + k, base + (k + 1) % 6, base + 6]);
                            }
                        }
                    }
                    continue;
                }
                let mut builder = Path::builder();
                for ring in &rings {
                    builder.begin(point(ring[0][0] as f32, ring[0][1] as f32));
                    for p in &ring[1..] {
                        builder.line_to(point(p[0] as f32, p[1] as f32));
                    }
                    builder.end(true);
                }
                let path = builder.build();
                let mut tess: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
                if FillTessellator::new()
                    .tessellate_path(
                        &path,
                        &FillOptions::default(),
                        &mut BuffersBuilder::new(&mut tess, RoofVertex),
                    )
                    .is_err()
                {
                    continue;
                }
                let base = roofs.0.len() as u32;
                for p in tess.vertices {
                    let p = [f64::from(p[0]), f64::from(p[1])];
                    let [x, y] = world(p);
                    roofs
                        .0
                        .push([x - bounds.x_min(), y - bounds.y_max(), ground(p) + height]);
                }
                roofs.1.extend(tess.indices.into_iter().map(|i| base + i));
                for ring in &rings {
                    for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                        if a == b
                            || (a[0] == b[0] && (a[0] == 0.0 || a[0] == 1.0))
                            || (a[1] == b[1] && (a[1] == 0.0 || a[1] == 1.0))
                        {
                            continue;
                        }
                        let [ax, ay] = world(a);
                        let [bx, by] = world(b);
                        let walls = if (by - ay) * -0.6 - (bx - ax) * 0.8 >= 0.0 {
                            &mut walls
                        } else {
                            &mut shaded_walls
                        };
                        let base = walls.0.len() as u32;
                        for (x, y, z) in [
                            (ax, ay, ground(a) + min_height),
                            (bx, by, ground(b) + min_height),
                            (bx, by, ground(b) + height),
                            (ax, ay, ground(a) + height),
                        ] {
                            walls.0.push([x - bounds.x_min(), y - bounds.y_max(), z]);
                        }
                        walls
                            .1
                            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
                    }
                }
            }
        }
    }
    vec![roofs, walls, trees, shaded_walls]
}

#[cfg(test)]
mod tests {
    use super::inside;
    #[test]
    fn polygon_containment() {
        let ring = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert!(inside(0.5, 0.5, &ring));
        assert!(!inside(1.5, 0.5, &ring));
    }
}
