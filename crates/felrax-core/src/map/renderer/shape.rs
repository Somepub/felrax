#[cfg(feature = "milgraphics")]
use crate::milgraphics::{VectorMilGraphic, VectorRgba};
use crate::ui_profile::{
    embedded_map_render_scale, map_drawing_stroke_scale, map_render_target_scale,
};
#[cfg(feature = "milgraphics")]
use galileo::render::PolygonPaint;
use galileo::render::{ImagePaint, LineCap, LinePaint};
use galileo::{
    Color,
    decoded_image::DecodedImage,
    layer::feature_layer::Feature as FeatureTrait,
    render::{
        point_paint::MarkerStyle,
        render_bundle::RenderBundle,
        text::{FontStyle, FontWeight, HorizontalAlignment, TextStyle, VerticalAlignment},
    },
    symbol::{CirclePointSymbol, SimplePolygonSymbol, Symbol},
};
#[cfg(feature = "milgraphics")]
use galileo_types::impls::{ClosedContour, Contour, Polygon};
use galileo_types::{
    cartesian::{Point2, Point3, Size, Vector2},
    geometry::Geom,
};
#[cfg(feature = "milgraphics")]
use std::borrow::Cow;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayerType {
    Draw,
    Marker,
    BackgroundImage,
}

#[derive(Clone, Debug)]
pub enum ShapeStyle {
    Point {
        color: Color,
        diameter_points: f64,
    },

    Polygon {
        fill: Color,
        outline: Color,
        stroke_width_points: f64,
    },

    Line {
        color: Color,
        stroke_width_points: f64,
    },

    ScreenCircle {
        fill_rgba: [u8; 4],
        radius_px: f32,
        outline: Option<(f32, [u8; 4])>,
        hide_on_overlay: bool,
    },

    ScreenImage {
        image: Arc<DecodedImage>,
        anchor: Vector2<f32>,
        size_px: Size<u32>,
    },

    WorldImage {
        image: Arc<DecodedImage>,
        vertices: [Point2; 4],
    },

    PhosphorIcon {
        image: Option<Arc<DecodedImage>>,
        label: String,
        label_color: Color,
        label_size: f32,
        icon_size_points: f32,
    },

    #[cfg(feature = "milgraphics")]
    MilGraphic {
        graphic: Arc<VectorMilGraphic>,
        stroke_width_points: f64,
        label_size_px: f32,
        corners: [Point2; 4],
    },
}

#[derive(Clone, Debug)]
pub struct ShapeFeature {
    pub geom: Geom<Point2>,
    pub style: ShapeStyle,
}

impl FeatureTrait for ShapeFeature {
    type Geom = Geom<Point2>;

    fn geometry(&self) -> &Self::Geom {
        &self.geom
    }
}

#[derive(Clone, Default)]
pub struct ShapeSymbol;

impl Symbol<ShapeFeature> for ShapeSymbol {
    fn render(
        &self,
        feature: &ShapeFeature,
        geometry: &Geom<Point3>,
        min_resolution: f64,
        bundle: &mut RenderBundle,
    ) {
        let render_scale = map_render_target_scale();
        let stroke_render_scale =
            embedded_map_render_scale() * render_scale * map_drawing_stroke_scale();
        match &feature.style {
            ShapeStyle::Point {
                color,
                diameter_points,
            } => {
                let sym = CirclePointSymbol::new(*color, *diameter_points * render_scale as f64);
                sym.render(feature, geometry, min_resolution, bundle);
            }

            ShapeStyle::Polygon {
                fill,
                outline,
                stroke_width_points,
            } => {
                let sym = SimplePolygonSymbol::new(*fill)
                    .with_stroke_color(*outline)
                    .with_stroke_width(*stroke_width_points * stroke_render_scale as f64);

                sym.render(feature, geometry, min_resolution, bundle);
            }

            ShapeStyle::Line {
                color,
                stroke_width_points,
            } => {
                let Geom::Contour(contour) = geometry else {
                    return;
                };
                bundle.add_line(
                    contour,
                    &LinePaint {
                        color: *color,
                        width: *stroke_width_points * stroke_render_scale as f64,
                        offset: 0.0,
                        line_cap: LineCap::Round,
                        dasharray: None,
                    },
                    min_resolution,
                );
            }

            ShapeStyle::ScreenCircle {
                fill_rgba,
                radius_px,
                outline,
                hide_on_overlay,
            } => {
                let Geom::Point(p) = geometry else {
                    return;
                };

                bundle.add_screen_circle(
                    p,
                    *radius_px,
                    *fill_rgba,
                    *outline,
                    Vector2::new(0.0, 0.0),
                    *hide_on_overlay,
                );
            }

            ShapeStyle::ScreenImage {
                image,
                anchor,
                size_px,
            } => {
                let Geom::Point(p) = geometry else {
                    return;
                };

                bundle.add_marker(
                    p,
                    &MarkerStyle::Image {
                        image: image.clone(),
                        anchor: *anchor,
                        size: Some(*size_px),
                    },
                );
            }

            ShapeStyle::WorldImage { image, vertices } => {
                bundle.add_image(image.clone(), *vertices, ImagePaint { opacity: 255 });
            }

            ShapeStyle::PhosphorIcon {
                image,
                label,
                label_color,
                label_size,
                icon_size_points,
            } => {
                let Geom::Point(point) = geometry else {
                    return;
                };

                if let Some(image) = image {
                    bundle.add_marker(
                        point,
                        &MarkerStyle::Image {
                            image: image.clone(),
                            anchor: Vector2::new(0.5, 0.5),
                            size: Some(image.size()),
                        },
                    );
                }

                if !label.trim().is_empty() {
                    let style = TextStyle {
                        font_family: vec!["Noto Sans".into()],
                        font_size: *label_size * render_scale,
                        font_color: *label_color,
                        horizontal_alignment: HorizontalAlignment::Center,
                        vertical_alignment: VerticalAlignment::Middle,
                        weight: FontWeight::NORMAL,
                        style: FontStyle::Normal,
                        outline_width: 2.0 * render_scale,
                        outline_color: Color::BLACK,
                    };
                    bundle.add_label(
                        point,
                        label,
                        &style,
                        Vector2::new(0.0, -*icon_size_points * 0.72 * render_scale),
                        false,
                        false,
                        None,
                    );
                }
            }

            #[cfg(feature = "milgraphics")]
            ShapeStyle::MilGraphic {
                graphic,
                stroke_width_points,
                label_size_px,
                ..
            } => {
                render_milgraphic(
                    graphic,
                    *stroke_width_points * stroke_render_scale as f64,
                    *label_size_px * render_scale,
                    min_resolution,
                    bundle,
                );
            }
        }
    }
}

#[cfg(feature = "milgraphics")]
fn render_milgraphic(
    graphic: &VectorMilGraphic,
    stroke_width_points: f64,
    label_size_px: f32,
    min_resolution: f64,
    bundle: &mut RenderBundle,
) {
    let label_zoom_multiplier = (3000.0 / min_resolution.max(f64::EPSILON))
        .sqrt()
        .clamp(0.3, 1.5) as f32;

    for path in &graphic.paths {
        if path.hatch {
            let hatch_color = path.stroke.unwrap_or(VectorRgba::BLACK);
            let hatch_paint = LinePaint {
                color: galileo_color(VectorRgba {
                    a: 64,
                    ..hatch_color
                }),
                width: (embedded_map_render_scale()
                    * map_render_target_scale()
                    * map_drawing_stroke_scale()) as f64,
                offset: 0.0,
                line_cap: LineCap::Butt,
                dasharray: None,
            };
            for contour in path.contours.iter().filter(|contour| contour.closed) {
                let points = contour
                    .points
                    .iter()
                    .map(|(x, y)| (*x, -*y))
                    .collect::<Vec<_>>();
                for (from, to) in diagonal_hatch_segments(&points, min_resolution * 8.0) {
                    bundle.add_line(
                        &Contour::new(
                            vec![
                                Point3::new(from.0, from.1, 0.0),
                                Point3::new(to.0, to.1, 0.0),
                            ],
                            false,
                        ),
                        &hatch_paint,
                        min_resolution,
                    );
                }
            }
        }

        if let Some(fill) = path.fill {
            for contour in path.contours.iter().filter(|contour| contour.closed) {
                let points = contour
                    .points
                    .iter()
                    .map(|(x, y)| Point3::new(*x, -*y, 0.0))
                    .collect::<Vec<_>>();
                if points.len() < 3 {
                    continue;
                }
                let polygon = Polygon::new(ClosedContour::new(points), vec![]);
                bundle.add_polygon(
                    &polygon,
                    &PolygonPaint {
                        color: galileo_color(fill),
                    },
                    min_resolution,
                );
            }
        }

        if let Some(stroke) = path.stroke {
            let paint = LinePaint {
                color: galileo_color(stroke),
                width: (stroke_width_points * path.stroke_width_ratio).max(
                    0.5 * map_render_target_scale() as f64 * map_drawing_stroke_scale() as f64,
                ),
                offset: 0.0,
                line_cap: LineCap::Round,
                dasharray: path
                    .dasharray
                    .as_ref()
                    .map(|values| Cow::Owned(values.clone())),
            };
            for contour in &path.contours {
                let points = contour
                    .points
                    .iter()
                    .map(|(x, y)| Point3::new(*x, -*y, 0.0))
                    .collect::<Vec<_>>();
                if points.len() >= 2 {
                    if contour.closed {
                        bundle.add_line(&ClosedContour::new(points), &paint, min_resolution);
                    } else {
                        bundle.add_line(&Contour::new(points, false), &paint, min_resolution);
                    }
                }
            }
        }
    }

    for label in &graphic.labels {
        let position = Point3::new(label.position.0, -label.position.1, 0.0);
        let endpoint_offset = endpoint_label_offset(graphic, label.position);
        let offset = Vector2::new(
            endpoint_offset.dx() + label.offset.0,
            endpoint_offset.dy() + label.offset.1,
        );
        let style = TextStyle {
            font_family: vec!["Noto Sans".into()],
            font_size: (label_size_px * label.size_ratio as f32 * label_zoom_multiplier).max(8.0),
            font_color: galileo_color(label.color),
            horizontal_alignment: HorizontalAlignment::Center,
            vertical_alignment: VerticalAlignment::Middle,
            weight: FontWeight::BOLD,
            style: FontStyle::Normal,
            outline_width: 4.0,
            outline_color: Color::WHITE,
        };
        bundle.add_label(&position, &label.text, &style, offset, false, false, None);
    }
}

#[cfg(feature = "milgraphics")]
fn diagonal_hatch_segments(polygon: &[(f64, f64)], spacing: f64) -> Vec<((f64, f64), (f64, f64))> {
    const MAX_HATCH_LINES: f64 = 2_048.0;

    if polygon.len() < 3 || spacing <= f64::EPSILON {
        return Vec::new();
    }
    let min_sum = polygon
        .iter()
        .map(|point| point.0 + point.1)
        .fold(f64::INFINITY, f64::min);
    let max_sum = polygon
        .iter()
        .map(|point| point.0 + point.1)
        .fold(f64::NEG_INFINITY, f64::max);
    let delta = (spacing * std::f64::consts::SQRT_2).max((max_sum - min_sum) / MAX_HATCH_LINES);
    let mut value = (min_sum / delta).floor() * delta;
    let mut result = Vec::new();
    while value <= max_sum + delta {
        let mut intersections = Vec::new();
        for index in 0..polygon.len() {
            let start = polygon[index];
            let end = polygon[(index + 1) % polygon.len()];
            let start_value = start.0 + start.1;
            let end_value = end.0 + end.1;
            let denominator = end_value - start_value;
            if denominator.abs() <= f64::EPSILON {
                continue;
            }
            let t = (value - start_value) / denominator;
            if (0.0..1.0).contains(&t) {
                intersections.push((
                    start.0 + (end.0 - start.0) * t,
                    start.1 + (end.1 - start.1) * t,
                ));
            }
        }
        intersections.sort_by(|left, right| {
            (left.0 - left.1)
                .partial_cmp(&(right.0 - right.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for pair in intersections.chunks_exact(2) {
            result.push((pair[0], pair[1]));
        }
        value += delta;
    }
    result
}

#[cfg(feature = "milgraphics")]
fn galileo_color(color: VectorRgba) -> Color {
    Color::rgba(color.r, color.g, color.b, color.a)
}

#[cfg(feature = "milgraphics")]
fn endpoint_label_offset(graphic: &VectorMilGraphic, label: (f64, f64)) -> Vector2<f32> {
    const OFFSET_PX: f64 = 12.0;

    for contour in graphic.paths.iter().flat_map(|path| &path.contours) {
        if contour.points.len() < 2 {
            continue;
        }
        let first = contour.points[0];
        let second = contour.points[1];
        if point_distance(first, label) <= 0.01 {
            return normalized_offset(first.0 - second.0, first.1 - second.1, OFFSET_PX);
        }

        let last = contour.points[contour.points.len() - 1];
        let before_last = contour.points[contour.points.len() - 2];
        if point_distance(last, label) <= 0.01 {
            return normalized_offset(last.0 - before_last.0, last.1 - before_last.1, OFFSET_PX);
        }
    }

    Vector2::new(0.0, 0.0)
}

#[cfg(feature = "milgraphics")]
fn normalized_offset(dx: f64, dy: f64, length: f64) -> Vector2<f32> {
    let magnitude = dx.hypot(dy);
    if magnitude <= f64::EPSILON {
        return Vector2::new(0.0, 0.0);
    }
    Vector2::new(
        (dx / magnitude * length) as f32,
        (dy / magnitude * length) as f32,
    )
}

#[cfg(feature = "milgraphics")]
fn point_distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}
