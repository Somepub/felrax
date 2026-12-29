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
use crate::milgraphics::{
    Cp, MilGraphic, MilGraphicOptions, VectorFontStyle, VectorLabel, VectorLineCap,
    VectorMilGraphic, VectorPaint, VectorPath, VectorRgba, VectorTextAnchor, VectorTextBaseline,
    diagonal_hatch_segments,
};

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
        source: Option<Arc<MilGraphicRenderSource>>,
        stroke_width_points: f64,
        label_size_px: f32,
        corners: [Point2; 4],
    },
}

/// Rebuilds resolution-dependent marks when the map scale changes.
#[cfg(feature = "milgraphics")]
#[derive(Debug)]
pub struct MilGraphicRenderSource {
    sidc: String,
    points: Vec<Cp>,
    options: MilGraphicOptions,
    cached: std::sync::Mutex<Option<(u64, Arc<VectorMilGraphic>)>>,
}

#[cfg(feature = "milgraphics")]
impl MilGraphicRenderSource {
    pub fn new(sidc: String, points: Vec<Cp>, options: MilGraphicOptions) -> Self {
        Self {
            sidc,
            points,
            options,
            cached: std::sync::Mutex::new(None),
        }
    }

    fn at_resolution(&self, resolution: f64) -> Option<Arc<VectorMilGraphic>> {
        if !resolution.is_finite() || resolution <= 0.0 {
            return None;
        }
        // Limit rebuilds during smooth zooming to 128 steps per octave.
        let resolution = 2.0_f64.powf((resolution.log2() * 128.0).round() / 128.0);
        let key = resolution.to_bits();
        let mut cache = self.cached.lock().ok()?;
        if let Some((cached_key, graphic)) = cache.as_ref()
            && *cached_key == key
        {
            return Some(Arc::clone(graphic));
        }
        let graphic = Arc::new(MilGraphic::vector_at_resolution(
            &self.sidc,
            &self.points,
            &self.options,
            resolution,
        )?);
        *cache = Some((key, Arc::clone(&graphic)));
        Some(graphic)
    }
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
                source,
                stroke_width_points,
                label_size_px,
                ..
            } => {
                let resolved = source
                    .as_ref()
                    .and_then(|source| source.at_resolution(min_resolution));
                render_milgraphic(
                    resolved.as_deref().unwrap_or(graphic),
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
    let Some(image) = crate::map::renderer::rasterize_symbol_svg(&svg, width, height, 2.0) else {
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
    for paint in graphic.ordered_paints() {
        match paint {
            VectorPaint::Path(index) => render_milgraphic_path(
                &graphic.paths[index],
                stroke_width_points,
                min_resolution,
                bundle,
            ),
            VectorPaint::Label(index) => {
                render_milgraphic_label(graphic, &graphic.labels[index], label_size_px, bundle)
            }
        }
    }
}

#[cfg(feature = "milgraphics")]
fn render_milgraphic_path(
    path: &VectorPath,
    stroke_width_points: f64,
    min_resolution: f64,
    bundle: &mut RenderBundle,
) {
    if path.hatch {
        let style = path.hatch_style;
        let hatch_color = style.map_or_else(
            || VectorRgba {
                a: 64,
                ..path.stroke.unwrap_or(VectorRgba::BLACK)
            },
            |style| style.color,
        );
        let render_scale =
            embedded_map_render_scale() * map_render_target_scale() * map_drawing_stroke_scale();
        let hatch_paint = LinePaint {
            color: galileo_color(hatch_color),
            width: (render_scale as f64 * style.map_or(1.0, |style| style.width)).max(0.1),
            offset: 0.0,
            line_cap: LineCap::Butt,
            dasharray: None,
        };
        for (exterior, holes) in path.fill_polygons() {
            let rings = std::iter::once(exterior)
                .chain(holes)
                .map(|index| {
                    path.contours[index]
                        .points
                        .iter()
                        .map(|(x, y)| (*x, -*y))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            let spacing = min_resolution * style.map_or(8.0, |style| style.size);
            let mut segments = diagonal_hatch_segments(&rings, spacing);
            if style.is_some_and(|style| style.cross) {
                let reflected: Vec<Vec<_>> = rings
                    .iter()
                    .map(|ring| ring.iter().map(|&(x, y)| (x, -y)).collect())
                    .collect();
                segments.extend(
                    diagonal_hatch_segments(&reflected, spacing)
                        .into_iter()
                        .map(|(a, b)| ((a.0, -a.1), (b.0, -b.1))),
                );
            }
            for (from, to) in segments {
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
        for (exterior, holes) in path.fill_polygons() {
            let contour = |index: usize| {
                ClosedContour::new(
                    path.contours[index]
                        .points
                        .iter()
                        .map(|(x, y)| Point3::new(*x, -*y, 0.0))
                        .collect::<Vec<_>>(),
                )
            };
            let polygon = Polygon::new(contour(exterior), holes.into_iter().map(contour).collect());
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
            width: (stroke_width_points * path.stroke_width_ratio)
                .max(0.5 * map_render_target_scale() as f64 * map_drawing_stroke_scale() as f64),
            offset: 0.0,
            line_cap: match path.line_cap {
                VectorLineCap::Round => LineCap::Round,
                VectorLineCap::Butt | VectorLineCap::Square => LineCap::Butt,
            },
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

#[cfg(feature = "milgraphics")]
fn render_milgraphic_label(
    graphic: &VectorMilGraphic,
    label: &VectorLabel,
    label_size_px: f32,
    bundle: &mut RenderBundle,
) {
    let position = Point3::new(label.position.0, -label.position.1, 0.0);
    let endpoint_offset = if label.anchor == VectorTextAnchor::Middle {
        endpoint_label_offset(graphic, label.position)
    } else {
        Vector2::new(0.0, 0.0)
    };
    let offset = Vector2::new(
        endpoint_offset.dx() + label.offset.0,
        endpoint_offset.dy() + label.offset.1,
    );
    let style = TextStyle {
        font_family: vec![label.style.family.clone(), "Noto Sans".into()],
        font_size: (label_size_px * label.size_ratio as f32)
            .max(MapSymbolSize::FeatureMilGraphicLabelMin.points()),
        font_color: galileo_color(label.color),
        horizontal_alignment: match label.anchor {
            VectorTextAnchor::Start => HorizontalAlignment::Left,
            VectorTextAnchor::Middle => HorizontalAlignment::Center,
            VectorTextAnchor::End => HorizontalAlignment::Right,
        },
        vertical_alignment: match label.baseline {
            VectorTextBaseline::Central | VectorTextBaseline::Middle => VerticalAlignment::Middle,
            VectorTextBaseline::Hanging | VectorTextBaseline::TextBeforeEdge => {
                VerticalAlignment::Top
            }
            _ => VerticalAlignment::Bottom,
        },
        weight: FontWeight::new(label.style.weight),
        style: match label.style.style {
            VectorFontStyle::Normal => FontStyle::Normal,
            VectorFontStyle::Italic => FontStyle::Italic,
            VectorFontStyle::Oblique => FontStyle::Oblique,
        },
        outline_width: label.outline.map_or(0.0, |outline| {
            (label_size_px * outline.width_ratio as f32).max(0.0)
        }),
        outline_color: label
            .outline
            .map_or(Color::WHITE, |outline| galileo_color(outline.color)),
    };
    if label.rotation.abs() > f32::EPSILON {
        if let Some(marker) = rotated_label_marker(label, style.font_size, offset) {
            bundle.add_marker(&position, &marker);
            return;
        }
    }
    bundle.add_label(&position, &label.text, &style, offset, false, false, None);
}

/// Galileo labels are screen-aligned. Rasterize the uncommon rotated case at
/// twice the display resolution and retain the anchor at the original position.
#[cfg(feature = "milgraphics")]
fn rotated_label_marker(
    label: &VectorLabel,
    font_size: f32,
    offset: Vector2<f32>,
) -> Option<MarkerStyle> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<HashMap<String, (Arc<DecodedImage>, usize)>>> = OnceLock::new();
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let lines = label.text.lines().count().max(1);
    let longest = label
        .text
        .lines()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);
    let width = font_size * (longest as f32 * 1.3 + 2.0);
    let height = font_size * (lines as f32 * 1.3 + 2.0);
    let extent = if label.anchor == VectorTextAnchor::Middle {
        1.0
    } else {
        2.0
    };
    let side = (width.hypot(height) * extent).ceil();
    if !side.is_finite() || !(1.0..=1024.0).contains(&side) {
        return None;
    }
    let side = side as u32;
    let center = side as f32 * 0.5;
    let anchor = match label.anchor {
        VectorTextAnchor::Start => "start",
        VectorTextAnchor::Middle => "middle",
        VectorTextAnchor::End => "end",
    };
    let baseline = match label.baseline {
        VectorTextBaseline::Central | VectorTextBaseline::Middle => "central",
        VectorTextBaseline::Hanging | VectorTextBaseline::TextBeforeEdge => "hanging",
        _ => "alphabetic",
    };
    let color =
        |rgba: VectorRgba| format!("#{:02x}{:02x}{:02x}{:02x}", rgba.r, rgba.g, rgba.b, rgba.a);
    let outline = label.outline.map_or_else(String::new, |outline| {
        format!(
            " stroke=\"{}\" stroke-width=\"{}\" stroke-linejoin=\"round\" paint-order=\"{}\"",
            color(outline.color),
            font_size * outline.width_ratio as f32,
            if outline.behind_fill {
                "stroke"
            } else {
                "fill"
            }
        )
    });
    let mut text = String::new();
    for (index, line) in label.text.lines().enumerate() {
        let y = center + (index as f32 - (lines - 1) as f32 * 0.5) * font_size * 1.15;
        text.push_str(&format!("<text x=\"{center}\" y=\"{y}\" text-anchor=\"{anchor}\" dominant-baseline=\"{baseline}\">{}</text>", escape(line)));
    }
    let font_style = match label.style.style {
        VectorFontStyle::Normal => "normal",
        VectorFontStyle::Italic => "italic",
        VectorFontStyle::Oblique => "oblique",
    };
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{side}\" height=\"{side}\"><g transform=\"rotate({} {center} {center})\" font-family=\"{}\" font-size=\"{font_size}\" font-weight=\"{}\" font-style=\"{font_style}\" fill=\"{}\"{outline}>{text}</g></svg>",
        label.rotation.to_degrees(),
        escape(&label.style.family),
        label.style.weight,
        color(label.color)
    );
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let cached = cache
        .lock()
        .ok()?
        .get(&svg)
        .map(|(image, _)| Arc::clone(image));
    let image = if let Some(image) = cached {
        image
    } else {
        let image = crate::map::renderer::rasterize_symbol_svg(&svg, side, side, 2.0)?;
        let mut entries = cache.lock().ok()?;
        let bytes = side as usize * side as usize * 4 * 4;
        if entries.values().map(|(_, size)| *size).sum::<usize>() + bytes > 32 * 1024 * 1024 {
            entries.clear();
        }
        entries.insert(svg, (Arc::clone(&image), bytes));
        image
    };
    Some(MarkerStyle::Image {
        image,
        anchor: Vector2::new(
            (center - offset.dx()) / side as f32,
            (center - offset.dy()) / side as f32,
        ),
        size: Some(Size::new(side, side)),
    })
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

#[cfg(all(test, feature = "milgraphics"))]
mod hatch_tests {
    use crate::milgraphics::diagonal_hatch_segments;

    #[test]
    fn hatch_does_not_cross_holes() {
        let rings = vec![
            vec![(0., 0.), (10., 0.), (10., 10.), (0., 10.)],
            vec![(3., 3.), (7., 3.), (7., 7.), (3., 7.)],
        ];
        let segments = diagonal_hatch_segments(&rings, 0.5);
        assert!(!segments.is_empty());
        for (start, end) in segments {
            for step in 0..=20 {
                let t = step as f64 / 20.0;
                let x = start.0 + (end.0 - start.0) * t;
                let y = start.1 + (end.1 - start.1) * t;
                assert!(!(x > 3.000001 && x < 6.999999 && y > 3.000001 && y < 6.999999));
            }
        }
    }
}
