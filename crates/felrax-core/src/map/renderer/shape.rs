//! Shape handling for map renderer.

use crate::ui_profile::{
    embedded_map_render_scale, map_drawing_stroke_scale, map_render_target_scale,
};
use galileo::render::{ImagePaint, LineCap, LinePaint};
use galileo::{
    Color,
    decoded_image::DecodedImage,
    layer::feature_layer::Feature as FeatureTrait,
    render::{point_paint::MarkerStyle, render_bundle::RenderBundle},
    symbol::{CirclePointSymbol, SimplePolygonSymbol, Symbol},
};
use galileo_types::{
    cartesian::{Point2, Point3, Size, Vector2},
    geometry::Geom,
};
use std::borrow::Cow;
use std::sync::{Arc, Once};

#[cfg(feature = "milgraphics")]
use crate::map::MapSymbolSize;

#[cfg(feature = "milgraphics")]
use crate::milgraphics::{VectorMilGraphic, VectorRgba};

#[cfg(feature = "milgraphics")]
use galileo::render::PolygonPaint;

#[cfg(feature = "milgraphics")]
use galileo::render::text::{
    FontStyle, FontWeight, HorizontalAlignment, TextStyle, VerticalAlignment,
};

#[cfg(feature = "milgraphics")]
use galileo_types::impls::{ClosedContour, Contour, Polygon};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayerType {
    Draw,
    Marker,
    BackgroundImage,
}

#[derive(Clone, Debug)]
pub enum ShapeStyle {
    TextAnchor(String),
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
        dasharray: Option<Vec<f64>>,
    },

    ScreenCircle {
        fill_rgba: [u8; 4],
        radius_px: f32,
        outline: Option<(f32, [u8; 4])>,
        hide_on_overlay: bool,
    },

    ScreenImage {
        route_end: Option<(Point2, u32, Color, Arc<str>)>,
        destination_group: Option<Arc<str>>,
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
        size_points: u32,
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
            ShapeStyle::TextAnchor(_) => {} // Glyphs are painted in the UI overlay.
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
                dasharray,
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
                        dasharray: dasharray.as_ref().map(|values| Cow::Owned(values.clone())),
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
                route_end,
                destination_group,
                image,
                anchor,
                size_px,
            } => {
                let Geom::Point(p) = geometry else {
                    return;
                };

                // The line and icon must be invalidated and submitted as one feature.
                if let Some((end, speed_kmh, color, group)) = route_end {
                    bundle.screen_group(group, |bundle| {
                        use galileo_types::cartesian::{CartesianPoint2d, CartesianPoint3d};
                        let distance = (p.x() - end.x()).hypot(p.y() - end.y());
                        if distance.is_finite() {
                            let clearance = [
                                size_px.width() as f32 * anchor.dx().max(1.0 - anchor.dx()),
                                size_px.height() as f32 * anchor.dy().max(1.0 - anchor.dy()),
                            ]
                            .map(|extent| extent.max(22.0 * render_scale) + 4.0 * render_scale);
                            add_route_badge(
                                bundle,
                                *p,
                                *end,
                                *speed_kmh,
                                render_scale,
                                clearance,
                                *color,
                            );
                        }
                        if distance.is_finite() && distance > 0.0 {
                            bundle.add_segment_arrow(
                                [[p.x(), p.y()], [end.x(), end.y()]],
                                render_scale,
                                26.0 * render_scale,
                                color.to_u8_array(),
                            );
                        }
                    });
                }
                let draw = |bundle: &mut RenderBundle| {
                    bundle.add_marker(
                        p,
                        &MarkerStyle::Image {
                            image: image.clone(),
                            anchor: *anchor,
                            size: Some(*size_px),
                        },
                    );
                };
                if let Some(group) = destination_group {
                    bundle.screen_group(group, draw);
                } else {
                    draw(bundle);
                }
            }

            ShapeStyle::WorldImage { image, vertices } => {
                bundle.add_image(image.clone(), *vertices, ImagePaint { opacity: 255 });
            }

            ShapeStyle::PhosphorIcon { image, .. } => {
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

pub(super) fn distance_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat1, lat2) = (a.0.to_radians(), b.0.to_radians());
    let dlat = (lat2 - lat1) / 2.;
    let dlon = (b.1 - a.1).to_radians() / 2.;
    let h = dlat.sin().powi(2) + lat1.cos() * lat2.cos() * dlon.sin().powi(2);
    12_742. * h.clamp(0., 1.).sqrt().asin()
}

fn add_route_badge(
    bundle: &mut RenderBundle,
    start: Point3,
    end: Point2,
    speed_kmh: u32,
    scale: f32,
    clearance: [f32; 2],
    color: Color,
) {
    use crate::map::web_mercator_to_lat_lon;
    use galileo_types::cartesian::{CartesianPoint2d, CartesianPoint3d};

    let km = distance_km(
        web_mercator_to_lat_lon(Point2::new(start.x(), start.y())),
        web_mercator_to_lat_lon(end),
    );
    let minutes = (km * 60.0 / f64::from(speed_kmh.max(1))).ceil() as u64;
    let label = if km < 1.0 {
        format!("{:.0} m, {minutes} min", km * 1000.0)
    } else {
        format!("{km:.1} km, {minutes} min")
    };
    let width = label.len() as u32 * 8 + 16;
    let height = 26;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
        <rect x="1" y="1" width="{inner}" height="24" rx="6" fill="#191919" stroke="{accent}" stroke-width="1.5"/>
        <text x="{center}" y="18" text-anchor="middle" font-family="Noto Sans" font-weight="bold" font-size="14" fill="white">{label}</text>
    </svg>"##,
        inner = width - 2,
        accent = format_args!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b()),
        center = width / 2
    );
    let Some(image) = super::rasterize_symbol_svg(&svg, width, height, 2.0) else {
        static REPORT: Once = Once::new();
        REPORT.call_once(|| log::error!("Felrax could not render the route badge"));
        return;
    };
    bundle.add_segment_marker(
        [[start.x(), start.y()], [end.x(), end.y()]],
        clearance,
        &MarkerStyle::Image {
            image,
            anchor: Vector2::new(0.5, 0.5),
            size: Some(Size::new(
                (width as f32 * scale).round() as u32,
                (height as f32 * scale).round() as u32,
            )),
        },
    );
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
            font_size: (label_size_px * label.size_ratio as f32 * label_zoom_multiplier)
                .max(MapSymbolSize::FeatureMilGraphicLabelMin.points()),
            font_color: galileo_color(label.color),
            horizontal_alignment: HorizontalAlignment::Center,
            vertical_alignment: VerticalAlignment::Middle,
            weight: FontWeight::BOLD,
            style: FontStyle::Normal,
            outline_width: MapSymbolSize::FeatureMilGraphicLabelOutline.points(),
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
        for pair in intersections.as_chunks::<2>().0 {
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
