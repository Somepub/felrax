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
    BBox, Cp, MilGraphic, MilGraphicOptions, VectorFontStyle, VectorHatch, VectorLabel,
    VectorLineCap, VectorMilGraphic, VectorPaint, VectorPath, VectorRgba, VectorTextAnchor,
    VectorTextBaseline,
};

#[cfg(feature = "milgraphics")]
use galileo::render::PolygonPaint;

#[cfg(feature = "milgraphics")]
use galileo::render::text::{
    FontStyle, FontWeight, HorizontalAlignment, TextStyle, VerticalAlignment,
};

#[cfg(feature = "milgraphics")]
use galileo_types::cartesian::Rect;

#[cfg(feature = "milgraphics")]
use galileo_types::impls::{ClosedContour, Contour, Polygon};

#[cfg(feature = "milgraphics")]
const MIN_MILGRAPHIC_STROKE_PX: f64 = 0.5;

#[cfg(feature = "milgraphics")]
const MAX_MILGRAPHIC_SPAN_PX: f64 = 131_072.0;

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
        source: Arc<MilGraphicRenderSource>,
        stroke_width_points: Option<f64>,
        dpi: f32,
    },
}

#[cfg(feature = "milgraphics")]
#[derive(Debug)]
pub struct MilGraphicRenderSource {
    sidc: String,
    points: Vec<Cp>,
    options: MilGraphicOptions,
    drawn: parking_lot::RwLock<DrawnMilGraphic>,
}

#[cfg(feature = "milgraphics")]
#[derive(Clone, Debug)]
pub struct DrawnMilGraphic {
    pub graphic: Arc<VectorMilGraphic>,
    pub bounds: BBox,
    pub resolution: f64,
}

#[cfg(feature = "milgraphics")]
impl DrawnMilGraphic {
    fn looks_the_same(&self, other: &Self) -> bool {
        let patterned = |path: &VectorPath| path.hatch || path.dasharray.is_some();
        let octaves = (other.resolution / self.resolution).log2().abs();
        octaves <= 0.5 && !self.graphic.paths.iter().any(patterned) && self.graphic == other.graphic
    }

    pub fn corners(&self) -> [Point2; 4] {
        let bounds = self.bounds;
        [
            Point2::new(bounds.x1(), -bounds.y2()),
            Point2::new(bounds.x1(), -bounds.y1()),
            Point2::new(bounds.x2(), -bounds.y1()),
            Point2::new(bounds.x2(), -bounds.y2()),
        ]
    }
}

#[cfg(feature = "milgraphics")]
impl MilGraphicRenderSource {
    pub fn new(
        sidc: String,
        points: Vec<Cp>,
        options: MilGraphicOptions,
        resolution: f64,
    ) -> Option<Self> {
        let drawn = draw_milgraphic(&sidc, &points, &options, resolution)?;
        Some(Self {
            sidc,
            points,
            options,
            drawn: parking_lot::RwLock::new(drawn),
        })
    }

    pub fn drawn(&self) -> DrawnMilGraphic {
        self.drawn.read().clone()
    }

    pub fn follows_resolution(&self) -> bool {
        MilGraphic::has_resolution_dependent_geometry(&self.sidc)
    }

    pub fn set_resolution(&self, resolution: f64) -> bool {
        if self.drawn.read().resolution == resolution {
            return false;
        }
        let Some(drawn) = draw_milgraphic(&self.sidc, &self.points, &self.options, resolution)
        else {
            return false;
        };
        if self.drawn.read().looks_the_same(&drawn) {
            return false;
        }
        *self.drawn.write() = drawn;
        true
    }

    pub fn is_within(&self, area: &Rect) -> bool {
        let bounds = self.drawn.read().bounds;
        bounds.x1() <= area.x_max()
            && bounds.x2() >= area.x_min()
            && -bounds.y2() <= area.y_max()
            && -bounds.y1() >= area.y_min()
    }
}

#[cfg(feature = "milgraphics")]
pub fn milgraphic_resolution(view: &galileo::MapView) -> f64 {
    view.resolution() / f64::from(view.dpi_scale_factor().max(f32::EPSILON))
}

#[cfg(feature = "milgraphics")]
fn draw_milgraphic(
    sidc: &str,
    points: &[Cp],
    options: &MilGraphicOptions,
    resolution: f64,
) -> Option<DrawnMilGraphic> {
    if !resolution.is_finite() || resolution <= 0.0 {
        return None;
    }
    let mut controls = BBox::empty();
    for point in points {
        controls.expand(point.x, point.y);
    }
    let span = controls.width().hypot(controls.height());
    let pixel =
        (resolution * f64::from(map_render_target_scale())).max(span / MAX_MILGRAPHIC_SPAN_PX);
    let (graphic, bounds) = MilGraphic::vector_at_resolution(sidc, points, options, pixel)
        .or_else(|| {
            let graphic = MilGraphic::with_options(sidc, points.to_vec(), options.clone());
            Some((graphic.as_vector()?, graphic.bbox()))
        })?;
    let finite = [bounds.x1(), bounds.y1(), bounds.x2(), bounds.y2()]
        .into_iter()
        .all(f64::is_finite);
    if !finite || (graphic.paths.is_empty() && graphic.labels.is_empty()) {
        return None;
    }
    Some(DrawnMilGraphic {
        graphic: Arc::new(graphic),
        bounds,
        resolution,
    })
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
                source,
                stroke_width_points,
                dpi,
            } => {
                let drawing_scale = f64::from(embedded_map_render_scale() * render_scale);
                let stroke_width = match stroke_width_points {
                    Some(points) => points * drawing_scale,
                    None if source.follows_resolution() => {
                        f64::from(MapSymbolSize::FeatureTacticalGraphicStroke.points())
                            * f64::from(render_scale)
                    }
                    None => {
                        f64::from(MapSymbolSize::FeatureMilGraphicStroke.points()) * drawing_scale
                    }
                };
                let scale = GraphicScale {
                    render: render_scale,
                    dpi: dpi.max(f32::EPSILON),
                };
                render_milgraphic(&source.drawn(), stroke_width, scale, bundle);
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
#[derive(Clone, Copy)]
struct GraphicScale {
    render: f32,
    dpi: f32,
}

#[cfg(feature = "milgraphics")]
fn render_milgraphic(
    drawn: &DrawnMilGraphic,
    stroke_width: f64,
    scale: GraphicScale,
    bundle: &mut RenderBundle,
) {
    let graphic = &drawn.graphic;
    let origin = [
        (drawn.bounds.x1() + drawn.bounds.x2()) * 0.5,
        (drawn.bounds.y1() + drawn.bounds.y2()) * -0.5,
    ]
    .map(|value| value as f32);
    let first_vertex = bundle.world_vertex_count();
    for paint in graphic.ordered_paints() {
        match paint {
            VectorPaint::Path(index) => render_milgraphic_path(
                &graphic.paths[index],
                stroke_width,
                scale,
                drawn.resolution,
                origin,
                bundle,
            ),
            VectorPaint::Label(index) => {
                render_milgraphic_label(&graphic.labels[index], scale, bundle)
            }
        }
    }
    bundle.offset_world_vertices(first_vertex, origin);
}

#[cfg(feature = "milgraphics")]
fn path_length(path: &VectorPath) -> f64 {
    let reach = |from: &(f64, f64), to: &(f64, f64)| (to.0 - from.0).hypot(to.1 - from.1);
    path.contours
        .iter()
        .map(|contour| {
            let line = &contour.points;
            let closing = match (contour.closed, line.first(), line.last()) {
                (true, Some(first), Some(last)) => reach(last, first),
                _ => 0.0,
            };
            closing
                + line
                    .windows(2)
                    .map(|pair| reach(&pair[0], &pair[1]))
                    .sum::<f64>()
        })
        .sum()
}

#[cfg(feature = "milgraphics")]
fn render_milgraphic_path(
    path: &VectorPath,
    stroke_width: f64,
    scale: GraphicScale,
    resolution: f64,
    origin: [f32; 2],
    bundle: &mut RenderBundle,
) {
    let pixel = f64::from(scale.render);
    let dpi = f64::from(scale.dpi);
    let display_resolution = resolution * dpi;
    let [origin_x, origin_y] = origin.map(f64::from);
    let local = |x: f64, y: f64| Point3::new(x - origin_x, -y - origin_y, 0.0);
    if path.hatch {
        let style = path.hatch_style.unwrap_or(VectorHatch {
            color: VectorRgba {
                a: 64,
                ..path.stroke.unwrap_or(VectorRgba::BLACK)
            },
            size: 8.0 * std::f64::consts::SQRT_2,
            width: 1.0,
            cross: false,
        });
        let hatch_paint = LinePaint {
            color: galileo_color(style.color),
            width: (pixel * style.width).max(0.1) / dpi,
            offset: 0.0,
            line_cap: LineCap::Butt,
            dasharray: None,
        };
        for (exterior, holes) in path.fill_polygons() {
            let rings = std::iter::once(exterior)
                .chain(holes)
                .map(|index| path.contours[index].points.clone())
                .collect::<Vec<_>>();
            for (from, to) in style.segments(&rings, resolution * pixel) {
                bundle.add_line(
                    &Contour::new(vec![local(from.0, from.1), local(to.0, to.1)], false),
                    &hatch_paint,
                    display_resolution,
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
                        .map(|(x, y)| local(*x, *y))
                        .collect::<Vec<_>>(),
                )
            };
            let polygon = Polygon::new(contour(exterior), holes.into_iter().map(contour).collect());
            bundle.add_polygon(
                &polygon,
                &PolygonPaint {
                    color: galileo_color(fill),
                },
                resolution,
            );
        }
    }

    if let Some(stroke) = path.stroke {
        let paint = LinePaint {
            color: galileo_color(stroke),
            width: path
                .stroke_width(stroke_width, pixel)
                .max(MIN_MILGRAPHIC_STROKE_PX * pixel)
                / dpi,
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
        let resolution = if paint.dasharray.is_some() {
            display_resolution.max(path_length(path) / MAX_MILGRAPHIC_SPAN_PX)
        } else {
            display_resolution
        };
        for contour in &path.contours {
            let points = contour
                .points
                .iter()
                .map(|(x, y)| local(*x, *y))
                .collect::<Vec<_>>();
            if points.len() >= 2 {
                if contour.closed {
                    bundle.add_line(&ClosedContour::new(points), &paint, resolution);
                } else {
                    bundle.add_line(&Contour::new(points, false), &paint, resolution);
                }
            }
        }
    }
}

#[cfg(feature = "milgraphics")]
fn render_milgraphic_label(label: &VectorLabel, scale: GraphicScale, bundle: &mut RenderBundle) {
    let position = Point3::new(label.position.0, -label.position.1, 0.0);
    let text_scale = scale.render * scale.dpi;
    let base_size = MapSymbolSize::FeatureMilGraphicLabel.points() * text_scale;
    let offset = Vector2::new(label.offset.0 * text_scale, label.offset.1 * text_scale);
    let style = TextStyle {
        font_family: vec![label.style.family.clone(), "Noto Sans".into()],
        font_size: base_size * label.size_ratio as f32,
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
            (base_size * outline.width_ratio as f32).max(0.0)
        }),
        outline_color: label
            .outline
            .map_or(Color::WHITE, |outline| galileo_color(outline.color)),
    };
    if label.rotation.abs() > f32::EPSILON
        && let Some(marker) = rotated_label_marker(label, scale)
    {
        bundle.add_marker(&position, &marker);
        return;
    }
    for (line, drop) in label.lines() {
        let below = offset.dy() + drop as f32 * style.font_size;
        let offset = Vector2::new(offset.dx(), -below);
        bundle.add_label(&position, line, &style, offset, false, false, None);
    }
}

#[cfg(feature = "milgraphics")]
fn rotated_label_marker(label: &VectorLabel, scale: GraphicScale) -> Option<MarkerStyle> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    type Cache = HashMap<(String, u32), (Arc<DecodedImage>, usize)>;

    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let base_size = MapSymbolSize::FeatureMilGraphicLabel.points() * scale.render;
    let font_size = base_size * label.size_ratio as f32;
    let outline_width = label.outline.map_or(0.0, |outline| {
        (base_size * outline.width_ratio as f32).max(0.0)
    });
    let offset = Vector2::new(label.offset.0 * scale.render, label.offset.1 * scale.render);
    let raster_scale = scale.dpi.max(2.0);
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
            outline_width,
            if outline.behind_fill {
                "stroke"
            } else {
                "fill"
            }
        )
    });
    let mut text = String::new();
    for (line, drop) in label.lines() {
        let y = center + drop as f32 * font_size;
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
    let key = (svg, raster_scale.to_bits());
    let cached = cache
        .lock()
        .ok()?
        .get(&key)
        .map(|(image, _)| Arc::clone(image));
    let image = if let Some(image) = cached {
        image
    } else {
        let image = crate::map::renderer::rasterize_symbol_svg(&key.0, side, side, raster_scale)?;
        let mut entries = cache.lock().ok()?;
        let bytes = image.byte_size();
        if entries.values().map(|(_, size)| *size).sum::<usize>() + bytes > 32 * 1024 * 1024 {
            entries.clear();
        }
        entries.insert(key, (Arc::clone(&image), bytes));
        image
    };
    let displayed = (side as f32 * scale.dpi).round() as u32;
    Some(MarkerStyle::Image {
        image,
        anchor: Vector2::new(
            (center - offset.dx()) / side as f32,
            (center - offset.dy()) / side as f32,
        ),
        size: Some(Size::new(displayed, displayed)),
    })
}

#[cfg(feature = "milgraphics")]
fn galileo_color(color: VectorRgba) -> Color {
    Color::rgba(color.r, color.g, color.b, color.a)
}

#[cfg(all(test, feature = "milgraphics"))]
mod milgraphic_tests {
    use crate::map::renderer::shape::{GraphicScale, draw_milgraphic, render_milgraphic};
    use crate::milgraphics::{Cp, MilGraphicOptions, diagonal_hatch_segments};
    use galileo::render::render_bundle::RenderBundle;

    #[test]
    fn close_zoom_does_not_multiply_the_marks_of_a_long_line() {
        let points = [Cp::new(0.0, 0.0), Cp::new(100_000.0, 0.0)];
        let marks = |resolution| {
            let options = MilGraphicOptions::default();
            let drawn = draw_milgraphic("TG:ForwardLineOfOwnTroops", &points, &options, resolution);
            let graphic = drawn.unwrap().graphic;
            let contours = graphic.paths.iter().flat_map(|path| &path.contours);
            contours.map(|line| line.points.len()).sum::<usize>()
        };
        assert!(marks(10.0) < marks(4.0));
        assert_eq!(marks(0.5), marks(0.05));
        assert!(marks(0.05) < 150_000);
    }

    #[test]
    fn close_zoom_does_not_multiply_the_dashes_of_a_long_line() {
        let vertices = |points: &[Cp], resolution| {
            let options = MilGraphicOptions::default();
            let drawn = draw_milgraphic("TG:CoordinatedFireLine", points, &options, resolution);
            let mut bundle = RenderBundle::default();
            let scale = GraphicScale {
                render: 1.0,
                dpi: 1.0,
            };
            render_milgraphic(&drawn.unwrap(), 2.0, scale, &mut bundle);
            bundle.world_vertex_count()
        };
        let straight = |length| [Cp::new(0.0, 0.0), Cp::new(length, 0.0)];
        assert!(vertices(&straight(1_000.0), 0.1) > vertices(&straight(1_000.0), 0.5));
        for length in [400_000.0, 4_000_000.0, 30_000_000.0] {
            let count = vertices(&straight(length), 0.0746);
            assert!((1_000..60_000).contains(&count), "{length} m has {count}");
        }
        let folded: Vec<_> = (0..200)
            .map(|index| Cp::new(f64::from(index % 2) * 100_000.0, f64::from(index)))
            .collect();
        assert!(vertices(&folded, 0.0746) < 60_000);
    }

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
