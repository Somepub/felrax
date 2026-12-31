//! Vector handling for the military graphics renderer.

use crate::{bbox::BBox, text::usvg_fontdb};
use resvg::usvg::{self, Node, Paint, Tree};
use std::fmt::Write as _;
use tiny_skia::PathSegment;

pub const REFERENCE_LINE_WIDTH_PX: f64 = 2.0;
pub const REFERENCE_FONT_SIZE_PX: f64 = 16.0;
const LINE_HEIGHT: f64 = 1.15;

pub type HatchLine = ((f64, f64), (f64, f64));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VectorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl VectorRgba {
    pub const BLACK: Self = Self {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorContour {
    pub points: Vec<(f64, f64)>,
    pub closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorFillRule {
    #[default]
    NonZero,
    EvenOdd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorLineCap {
    Butt,
    #[default]
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorLineJoin {
    Miter,
    MiterClip,
    #[default]
    Round,
    Bevel,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorPath {
    pub contours: Vec<VectorContour>,
    pub fill: Option<VectorRgba>,
    pub fill_rule: VectorFillRule,
    pub stroke: Option<VectorRgba>,
    pub line_cap: VectorLineCap,
    pub line_join: VectorLineJoin,
    pub stroke_width_ratio: f64,
    pub fixed_width: bool,
    pub dasharray: Option<Vec<f64>>,
    pub hatch: bool,
    pub hatch_style: Option<VectorHatch>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VectorHatch {
    pub color: VectorRgba,
    /// Pattern tile size and line width in screen pixels at the reference scale.
    pub size: f64,
    pub width: f64,
    pub cross: bool,
}

impl VectorPath {
    pub fn stroke_width(&self, line_width: f64, pixel: f64) -> f64 {
        let base = if self.fixed_width {
            REFERENCE_LINE_WIDTH_PX * pixel
        } else {
            line_width
        };
        base * self.stroke_width_ratio
    }
}

#[cfg(any(feature = "milgraphics", test))]
impl VectorPath {
    /// Group simple, non-intersecting contours into polygon exteriors and holes.
    /// The returned indices refer to `contours`. Open subpaths are implicitly
    /// closed for filling, as in SVG.
    pub(crate) fn fill_polygons(&self) -> Vec<(usize, Vec<usize>)> {
        let areas: Vec<f64> = self
            .contours
            .iter()
            .map(|contour| signed_area(&contour.points))
            .collect();
        let parents: Vec<Option<usize>> = self
            .contours
            .iter()
            .enumerate()
            .map(|(index, contour)| {
                let point = *contour.points.first()?;
                (0..self.contours.len())
                    .filter(|&other| {
                        other != index
                            && areas[other].abs() > areas[index].abs()
                            && point_in_ring(point, &self.contours[other].points)
                    })
                    .min_by(|&a, &b| areas[a].abs().total_cmp(&areas[b].abs()))
            })
            .collect();
        let mut polygons: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut boundaries: Vec<(usize, bool)> = Vec::new();
        for index in 0..self.contours.len() {
            if areas[index] == 0.0 || !areas[index].is_finite() {
                continue;
            }
            let mut winding = 0i32;
            let mut depth = 0usize;
            let mut parent = parents[index];
            while let Some(ancestor) = parent {
                winding += if areas[ancestor] > 0.0 { 1 } else { -1 };
                depth += 1;
                parent = parents[ancestor];
            }
            let (outside, inside) = match self.fill_rule {
                VectorFillRule::NonZero => (
                    winding != 0,
                    winding + if areas[index] > 0.0 { 1 } else { -1 } != 0,
                ),
                VectorFillRule::EvenOdd => (!depth.is_multiple_of(2), depth.is_multiple_of(2)),
            };
            if outside != inside {
                boundaries.push((index, inside));
            }
        }
        // Exteriors can occur after their holes in the source path.
        for &(index, is_exterior) in &boundaries {
            if is_exterior {
                polygons.push((index, Vec::new()));
            }
        }
        for &(index, is_exterior) in &boundaries {
            if is_exterior {
                continue;
            }
            let mut parent = parents[index];
            while let Some(ancestor) = parent {
                if let Some((_, holes)) = polygons.iter_mut().find(|(outer, _)| *outer == ancestor)
                {
                    holes.push(index);
                    break;
                }
                parent = parents[ancestor];
            }
        }
        polygons
    }
}

#[cfg(any(feature = "milgraphics", test))]
fn signed_area(points: &[(f64, f64)]) -> f64 {
    let Some(&(origin_x, origin_y)) = points.first() else {
        return 0.0;
    };
    if points.len() < 3 {
        return 0.0;
    }
    // Translate first to reduce cancellation for large map coordinates.
    points
        .windows(2)
        .map(|pair| {
            let (ax, ay) = (pair[0].0 - origin_x, pair[0].1 - origin_y);
            let (bx, by) = (pair[1].0 - origin_x, pair[1].1 - origin_y);
            ax * by - bx * ay
        })
        .sum::<f64>()
        * 0.5
}

#[cfg(any(feature = "milgraphics", test))]
fn point_in_ring(point: (f64, f64), ring: &[(f64, f64)]) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = ring[ring.len() - 1];
    for &current in ring {
        if (current.1 > point.1) != (previous.1 > point.1)
            && point.0
                < (previous.0 - current.0) * (point.1 - current.1) / (previous.1 - current.1)
                    + current.0
        {
            inside = !inside;
        }
        previous = current;
    }
    inside
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorLabel {
    pub position: (f64, f64),
    pub text: String,
    pub color: VectorRgba,
    pub size_ratio: f64,
    pub offset: (f32, f32),
    /// Clockwise rotation in screen-space radians around the offset anchor.
    pub rotation: f32,
    pub anchor: VectorTextAnchor,
    pub baseline: VectorTextBaseline,
    pub style: VectorTextStyle,
    pub outline: Option<VectorTextOutline>,
}

impl VectorLabel {
    pub fn lines(&self) -> impl Iterator<Item = (&str, f64)> {
        let below = self.text.split('\n').count() as f64 - 1.0;
        let first = match self.baseline {
            VectorTextBaseline::Central | VectorTextBaseline::Middle => -below * 0.5,
            VectorTextBaseline::Alphabetic | VectorTextBaseline::TextAfterEdge => -below,
            _ => 0.0,
        };
        self.text
            .split('\n')
            .enumerate()
            .map(move |(index, line)| (line, (first + index as f64) * LINE_HEIGHT))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VectorTextOutline {
    pub color: VectorRgba,
    /// Outline width relative to the base font size.
    pub width_ratio: f64,
    pub behind_fill: bool,
}

impl VectorTextOutline {
    pub const WHITE: Self = Self {
        color: VectorRgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        },
        width_ratio: 0.25,
        behind_fill: true,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorTextBaseline {
    Auto,
    UseScript,
    NoChange,
    ResetSize,
    Ideographic,
    Alphabetic,
    Hanging,
    Mathematical,
    #[default]
    Central,
    Middle,
    TextAfterEdge,
    TextBeforeEdge,
}

impl VectorTextBaseline {
    fn svg_value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::UseScript => "use-script",
            Self::NoChange => "no-change",
            Self::ResetSize => "reset-size",
            Self::Ideographic => "ideographic",
            Self::Alphabetic => "alphabetic",
            Self::Hanging => "hanging",
            Self::Mathematical => "mathematical",
            Self::Central => "central",
            Self::Middle => "middle",
            Self::TextAfterEdge => "text-after-edge",
            Self::TextBeforeEdge => "text-before-edge",
        }
    }

    fn from_usvg(value: usvg::DominantBaseline) -> Self {
        match value {
            usvg::DominantBaseline::Auto => Self::Auto,
            usvg::DominantBaseline::UseScript => Self::UseScript,
            usvg::DominantBaseline::NoChange => Self::NoChange,
            usvg::DominantBaseline::ResetSize => Self::ResetSize,
            usvg::DominantBaseline::Ideographic => Self::Ideographic,
            usvg::DominantBaseline::Alphabetic => Self::Alphabetic,
            usvg::DominantBaseline::Hanging => Self::Hanging,
            usvg::DominantBaseline::Mathematical => Self::Mathematical,
            usvg::DominantBaseline::Central => Self::Central,
            usvg::DominantBaseline::Middle => Self::Middle,
            usvg::DominantBaseline::TextAfterEdge => Self::TextAfterEdge,
            usvg::DominantBaseline::TextBeforeEdge => Self::TextBeforeEdge,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorFontStyle {
    #[default]
    Normal,
    Italic,
    Oblique,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VectorTextStyle {
    pub family: String,
    pub weight: u16,
    pub style: VectorFontStyle,
}

impl Default for VectorTextStyle {
    fn default() -> Self {
        Self {
            family: "Noto Sans".into(),
            weight: 700,
            style: VectorFontStyle::Normal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VectorTextAnchor {
    Start,
    #[default]
    Middle,
    End,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct VectorMilGraphic {
    pub paths: Vec<VectorPath>,
    pub labels: Vec<VectorLabel>,
    /// Paint order from an imported SVG. An empty order paints paths before labels.
    pub paint_order: Vec<VectorPaint>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum VectorPaint {
    Path(usize),
    Label(usize),
}

impl VectorMilGraphic {
    /// Ignore stale or duplicate entries and append elements added after import.
    pub fn ordered_paints(&self) -> impl Iterator<Item = VectorPaint> + '_ {
        let imported = (!self.paint_order.is_empty()).then(|| {
            let mut paths_seen = vec![false; self.paths.len()];
            let mut labels_seen = vec![false; self.labels.len()];
            let mut order = Vec::with_capacity(self.paths.len() + self.labels.len());
            for &paint in &self.paint_order {
                let seen = match paint {
                    VectorPaint::Path(index) => paths_seen.get_mut(index),
                    VectorPaint::Label(index) => labels_seen.get_mut(index),
                };
                if let Some(seen) = seen.filter(|seen| !**seen) {
                    *seen = true;
                    order.push(paint);
                }
            }
            order.extend(
                paths_seen
                    .iter()
                    .enumerate()
                    .filter_map(|(index, seen)| (!seen).then_some(VectorPaint::Path(index))),
            );
            order.extend(
                labels_seen
                    .iter()
                    .enumerate()
                    .filter_map(|(index, seen)| (!seen).then_some(VectorPaint::Label(index))),
            );
            order
        });
        imported.into_iter().flatten().chain(
            (0..self.paths.len())
                .map(VectorPaint::Path)
                .chain((0..self.labels.len()).map(VectorPaint::Label))
                .filter(|_| self.paint_order.is_empty()),
        )
    }

    pub fn from_svg(svg: &str, base_stroke_width: f64, base_font_size: f64) -> Option<Self> {
        let options = usvg::Options {
            fontdb: usvg_fontdb(),
            font_family: "Noto Sans".to_owned(),
            ..Default::default()
        };
        let tree = Tree::from_str(svg, &options).ok()?;
        let mut graphic = Self::default();
        collect_group(
            tree.root(),
            base_stroke_width.max(f64::EPSILON),
            base_font_size.max(f64::EPSILON),
            &mut graphic,
        );
        Some(graphic)
    }

    pub fn to_svg(&self, bbox: BBox) -> String {
        let span = bbox.width().hypot(bbox.height()).max(1.0);
        self.to_svg_with_style(bbox, span * 0.0125, span * 0.06)
    }

    /// Export with stroke and font sizes in the same units as the vector.
    pub fn to_svg_with_style(&self, bbox: BBox, stroke_width: f64, font_size: f64) -> String {
        let span = bbox.width().hypot(bbox.height()).max(1.0);
        let pixel = font_size / REFERENCE_FONT_SIZE_PX;
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\">",
            bbox.x1(),
            bbox.y1(),
            bbox.width(),
            bbox.height()
        );
        if self.paths.iter().any(|path| path.hatch) {
            svg.push_str("<defs>");
            for (index, path) in self.paths.iter().enumerate().filter(|(_, path)| path.hatch) {
                let style = path.hatch_style;
                let color = css_color(style.map_or_else(
                    || VectorRgba {
                        a: 64,
                        ..path.stroke.unwrap_or(VectorRgba::BLACK)
                    },
                    |style| style.color,
                ));
                let spacing = style.map_or(span * 0.025, |style| style.size * pixel);
                let width = style.map_or(stroke_width * 0.5, |style| style.width * pixel);
                let _ = write!(
                    svg,
                    "<pattern id=\"hatch-{index}\" patternUnits=\"userSpaceOnUse\" \
                     width=\"{spacing}\" height=\"{spacing}\">\
                     <path d=\"M0 {spacing}L{spacing} 0{}\" stroke=\"{color}\" stroke-width=\"{width}\"/>",
                    if style.is_some_and(|style| style.cross) {
                        format!("M0 0L{spacing} {spacing}")
                    } else {
                        String::new()
                    }
                );
                svg.push_str("</pattern>");
            }
            svg.push_str("</defs>");
        }
        let mut path_svg = vec![String::new(); self.paths.len()];
        let mut label_svg = vec![String::new(); self.labels.len()];
        for (path_index, path) in self.paths.iter().enumerate() {
            let output = &mut path_svg[path_index];
            let mut data = String::new();
            let mut has_closed_contour = false;
            for contour in &path.contours {
                if contour.points.len() < 2 {
                    continue;
                }
                for (index, point) in contour.points.iter().enumerate() {
                    let command = if index == 0 { 'M' } else { 'L' };
                    let _ = write!(data, "{command} {},{} ", point.0, point.1);
                }
                if contour.closed {
                    data.push('Z');
                    has_closed_contour = true;
                }
            }
            if data.is_empty() {
                continue;
            }
            let fill = path.fill.map(css_color).unwrap_or_else(|| {
                if path.hatch && has_closed_contour {
                    format!("url(#hatch-{path_index})")
                } else {
                    "none".to_owned()
                }
            });
            let stroke = path
                .stroke
                .map(css_color)
                .unwrap_or_else(|| "none".to_owned());
            let path_width = path.stroke_width(stroke_width, pixel);
            let _ = write!(
                output,
                "<path d=\"{data}\" fill=\"{fill}\" fill-rule=\"{}\" stroke=\"{stroke}\" stroke-width=\"{}\"",
                match path.fill_rule {
                    VectorFillRule::NonZero => "nonzero",
                    VectorFillRule::EvenOdd => "evenodd",
                },
                path_width
            );
            if let Some(dash) = &path.dasharray {
                let values = dash
                    .iter()
                    .map(|value| format!("{}", value * path_width))
                    .collect::<Vec<_>>()
                    .join(",");
                let _ = write!(output, " stroke-dasharray=\"{values}\"");
            }
            let cap = match path.line_cap {
                VectorLineCap::Butt => "butt",
                VectorLineCap::Round => "round",
                VectorLineCap::Square => "square",
            };
            let join = match path.line_join {
                VectorLineJoin::Miter => "miter",
                VectorLineJoin::MiterClip => "miter-clip",
                VectorLineJoin::Round => "round",
                VectorLineJoin::Bevel => "bevel",
            };
            let _ = write!(
                output,
                " stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\"/>"
            );
        }
        for (index, label) in self.labels.iter().enumerate() {
            let output = &mut label_svg[index];
            let outline = label.outline.map(|outline| {
                format!(
                    " stroke=\"{}\" stroke-width=\"{}\" paint-order=\"{}\" stroke-linejoin=\"round\"",
                    css_color(outline.color), font_size * outline.width_ratio,
                    if outline.behind_fill { "stroke" } else { "fill" }
                )
            }).unwrap_or_default();
            let x = label.position.0 + f64::from(label.offset.0) * pixel;
            let y = label.position.1 + f64::from(label.offset.1) * pixel;
            let size = font_size * label.size_ratio;
            for (line, drop) in label.lines() {
                let line_y = y + drop * size;
                let _ = write!(
                    output,
                    "<text x=\"{x}\" y=\"{line_y}\" transform=\"rotate({} {x} {y})\" text-anchor=\"{}\" dominant-baseline=\"{}\" font-family=\"{}\" \
                     font-weight=\"{}\" font-style=\"{}\" font-size=\"{size}\" fill=\"{}\"{}>{}</text>",
                    label.rotation.to_degrees(),
                    match label.anchor {
                        VectorTextAnchor::Start => "start",
                        VectorTextAnchor::Middle => "middle",
                        VectorTextAnchor::End => "end",
                    },
                    label.baseline.svg_value(),
                    escape_xml(&label.style.family),
                    label.style.weight,
                    match label.style.style {
                        VectorFontStyle::Normal => "normal",
                        VectorFontStyle::Italic => "italic",
                        VectorFontStyle::Oblique => "oblique",
                    },
                    css_color(label.color),
                    outline,
                    escape_xml(line),
                );
            }
        }
        for paint in self.ordered_paints() {
            svg.push_str(match paint {
                VectorPaint::Path(index) => &path_svg[index],
                VectorPaint::Label(index) => &label_svg[index],
            });
        }
        svg.push_str("</svg>");
        svg
    }
}

fn css_color(color: VectorRgba) -> String {
    format!(
        "rgba({},{},{},{})",
        color.r,
        color.g,
        color.b,
        color.a as f64 / 255.0
    )
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn collect_group(
    group: &usvg::Group,
    base_stroke_width: f64,
    base_font_size: f64,
    output: &mut VectorMilGraphic,
) {
    for node in group.children() {
        match node {
            Node::Group(group) => {
                collect_group(group, base_stroke_width, base_font_size, output);
            }
            Node::Path(path) => {
                let Some(data) = path.data().clone().transform(path.abs_transform()) else {
                    continue;
                };
                let contours = flatten_path(&data);
                if contours.is_empty() {
                    continue;
                }

                let fill = path
                    .fill()
                    .and_then(|fill| rgba(fill.paint(), fill.opacity().get()));
                let stroke = path
                    .stroke()
                    .and_then(|stroke| rgba(stroke.paint(), stroke.opacity().get()));
                let stroke_width_ratio = path
                    .stroke()
                    .map(|stroke| {
                        stroke.width().get() as f64 * transform_scale(path.abs_transform())
                            / base_stroke_width
                    })
                    .unwrap_or(1.0);
                let dasharray = path.stroke().and_then(|stroke| {
                    stroke.dasharray().map(|values| {
                        values
                            .iter()
                            .map(|value| *value as f64 / stroke.width().get() as f64)
                            .collect()
                    })
                });

                output.paths.push(VectorPath {
                    contours,
                    fill,
                    fill_rule: match path.fill().map(|fill| fill.rule()) {
                        Some(usvg::FillRule::EvenOdd) => VectorFillRule::EvenOdd,
                        _ => VectorFillRule::NonZero,
                    },
                    stroke,
                    line_cap: match path.stroke().map(|stroke| stroke.linecap()) {
                        Some(usvg::LineCap::Butt) => VectorLineCap::Butt,
                        Some(usvg::LineCap::Square) => VectorLineCap::Square,
                        _ => VectorLineCap::Round,
                    },
                    line_join: match path.stroke().map(|stroke| stroke.linejoin()) {
                        Some(usvg::LineJoin::Miter) => VectorLineJoin::Miter,
                        Some(usvg::LineJoin::MiterClip) => VectorLineJoin::MiterClip,
                        Some(usvg::LineJoin::Bevel) => VectorLineJoin::Bevel,
                        _ => VectorLineJoin::Round,
                    },
                    stroke_width_ratio,
                    fixed_width: false,
                    dasharray,
                    hatch: false,
                    hatch_style: None,
                });
                output
                    .paint_order
                    .push(VectorPaint::Path(output.paths.len() - 1));
            }
            Node::Text(text) => {
                for chunk in text.chunks() {
                    let (Some(x), Some(y)) = (chunk.x(), chunk.y()) else {
                        continue;
                    };
                    let mut point = tiny_skia::Point::from_xy(x, y);
                    text.abs_transform().map_point(&mut point);
                    let span = chunk.spans().first();
                    let color = span
                        .and_then(|span| span.fill())
                        .and_then(|fill| rgba(fill.paint(), fill.opacity().get()))
                        .unwrap_or(VectorRgba {
                            r: 0,
                            g: 0,
                            b: 0,
                            a: 255,
                        });
                    let size_ratio = span
                        .map(|span| {
                            let (_, scale_y) = text.abs_transform().get_scale();
                            span.font_size().get() as f64 * f64::from(scale_y) / base_font_size
                        })
                        .unwrap_or(1.0);
                    let outline = span.and_then(|span| span.stroke()).and_then(|stroke| {
                        rgba(stroke.paint(), stroke.opacity().get()).map(|color| {
                            VectorTextOutline {
                                color,
                                width_ratio: stroke.width().get() as f64
                                    * transform_scale(text.abs_transform())
                                    / base_font_size,
                                behind_fill: span.is_some_and(|span| {
                                    span.paint_order() == usvg::PaintOrder::StrokeAndFill
                                }),
                            }
                        })
                    });
                    let style = span
                        .map(|span| {
                            let font = span.font();
                            VectorTextStyle {
                                family: font
                                    .families()
                                    .first()
                                    .map(|family| match family {
                                        usvg::FontFamily::Named(name) => name.clone(),
                                        other => other.to_string(),
                                    })
                                    .unwrap_or_else(|| "Noto Sans".into()),
                                weight: font.weight(),
                                style: match font.style() {
                                    usvg::FontStyle::Italic => VectorFontStyle::Italic,
                                    usvg::FontStyle::Oblique => VectorFontStyle::Oblique,
                                    _ => VectorFontStyle::Normal,
                                },
                            }
                        })
                        .unwrap_or_default();

                    output.labels.push(VectorLabel {
                        position: (point.x as f64, point.y as f64),
                        text: chunk.text().to_owned(),
                        color,
                        size_ratio,
                        offset: (0.0, 0.0),
                        rotation: text.abs_transform().ky.atan2(text.abs_transform().sx),
                        anchor: match chunk.anchor() {
                            usvg::TextAnchor::Start => VectorTextAnchor::Start,
                            usvg::TextAnchor::Middle => VectorTextAnchor::Middle,
                            usvg::TextAnchor::End => VectorTextAnchor::End,
                        },
                        style,
                        outline,
                        baseline: span
                            .map(|span| VectorTextBaseline::from_usvg(span.dominant_baseline()))
                            .unwrap_or_default(),
                    });
                    output
                        .paint_order
                        .push(VectorPaint::Label(output.labels.len() - 1));
                }
            }
            Node::Image(_) => {}
        }
    }
}

// A scalar stroke cannot represent nonuniform SVG transforms. The geometric
// mean preserves the width for uniform transforms and approximates the rest.
fn transform_scale(transform: tiny_skia::Transform) -> f64 {
    let (x, y) = transform.get_scale();
    (f64::from(x) * f64::from(y)).sqrt()
}

fn rgba(paint: &Paint, opacity: f32) -> Option<VectorRgba> {
    let Paint::Color(color) = paint else {
        return None;
    };
    Some(VectorRgba {
        r: color.red,
        g: color.green,
        b: color.blue,
        a: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
    })
}

fn flatten_path(path: &tiny_skia::Path) -> Vec<VectorContour> {
    let mut contours = Vec::new();
    let mut points = Vec::new();
    let mut current = tiny_skia::Point::from_xy(0.0, 0.0);

    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(point) => {
                finish_contour(&mut contours, &mut points, false);
                points.push((point.x as f64, point.y as f64));
                current = point;
            }
            PathSegment::LineTo(point) => {
                points.push((point.x as f64, point.y as f64));
                current = point;
            }
            PathSegment::QuadTo(control, end) => {
                let start = (current.x as f64, current.y as f64);
                let control = (control.x as f64, control.y as f64);
                let end_point = (end.x as f64, end.y as f64);
                let toward = |a: (f64, f64), b: (f64, f64)| {
                    (
                        a.0 + (b.0 - a.0) * (2.0 / 3.0),
                        a.1 + (b.1 - a.1) * (2.0 / 3.0),
                    )
                };
                flatten_cubic(
                    start,
                    toward(start, control),
                    toward(end_point, control),
                    end_point,
                    &mut points,
                );
                current = end;
            }
            PathSegment::CubicTo(control_a, control_b, end) => {
                let tuple = |p: tiny_skia::Point| (p.x as f64, p.y as f64);
                flatten_cubic(
                    tuple(current),
                    tuple(control_a),
                    tuple(control_b),
                    tuple(end),
                    &mut points,
                );
                current = end;
            }
            PathSegment::Close => {
                finish_contour(&mut contours, &mut points, true);
            }
        }
    }
    finish_contour(&mut contours, &mut points, false);
    contours
}

// Subdivide in source coordinates. Relative tolerance keeps the result stable
// across map units, and the depth limit bounds work for pathological curves.
fn flatten_cubic(
    start: (f64, f64),
    control_a: (f64, f64),
    control_b: (f64, f64),
    end: (f64, f64),
    output: &mut Vec<(f64, f64)>,
) {
    let distance = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
    let length =
        distance(start, control_a) + distance(control_a, control_b) + distance(control_b, end);
    let tolerance = length * 0.0005;
    fn midpoint(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
        ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)
    }
    fn subdivide(
        p: (f64, f64),
        a: (f64, f64),
        b: (f64, f64),
        q: (f64, f64),
        tolerance: f64,
        depth: u8,
        out: &mut Vec<(f64, f64)>,
    ) {
        let distance = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
        let chord = distance(p, q);
        let perimeter = distance(p, a) + distance(a, b) + distance(b, q);
        let line_distance = |point: (f64, f64)| {
            if chord <= f64::EPSILON {
                distance(point, p)
            } else {
                ((q.0 - p.0) * (point.1 - p.1) - (q.1 - p.1) * (point.0 - p.0)).abs() / chord
            }
        };
        if depth >= 10
            || (line_distance(a).max(line_distance(b)) <= tolerance
                && perimeter - chord <= tolerance)
        {
            out.push(q);
            return;
        }
        let pa = midpoint(p, a);
        let ab = midpoint(a, b);
        let bq = midpoint(b, q);
        let left = midpoint(pa, ab);
        let right = midpoint(ab, bq);
        let center = midpoint(left, right);
        subdivide(p, pa, left, center, tolerance, depth + 1, out);
        subdivide(center, right, bq, q, tolerance, depth + 1, out);
    }
    subdivide(start, control_a, control_b, end, tolerance, 0, output);
}

fn finish_contour(contours: &mut Vec<VectorContour>, points: &mut Vec<(f64, f64)>, closed: bool) {
    if points.len() >= 2 {
        contours.push(VectorContour {
            points: std::mem::take(points),
            closed,
        });
    } else {
        points.clear();
    }
}

impl VectorHatch {
    pub fn segments(&self, rings: &[Vec<(f64, f64)>], pixel: f64) -> Vec<HatchLine> {
        let spacing = self.size * pixel / std::f64::consts::SQRT_2;
        let mut lines = diagonal_hatch_segments(rings, spacing);
        if self.cross {
            let flipped = |&(x, y): &(f64, f64)| (x, -y);
            let mirrored: Vec<Vec<_>> = rings
                .iter()
                .map(|ring| ring.iter().map(flipped).collect())
                .collect();
            lines.extend(
                diagonal_hatch_segments(&mirrored, spacing)
                    .iter()
                    .map(|(start, end)| (flipped(start), flipped(end))),
            );
        }
        lines
    }
}

pub fn diagonal_hatch_segments(rings: &[Vec<(f64, f64)>], spacing: f64) -> Vec<HatchLine> {
    const MAX_HATCH_LINES: f64 = 2_048.0;

    if rings.is_empty() || !spacing.is_finite() || spacing <= f64::EPSILON {
        return Vec::new();
    }
    let min_sum = rings
        .iter()
        .flatten()
        .map(|point| point.0 + point.1)
        .fold(f64::INFINITY, f64::min);
    let max_sum = rings
        .iter()
        .flatten()
        .map(|point| point.0 + point.1)
        .fold(f64::NEG_INFINITY, f64::max);
    if !min_sum.is_finite() || !max_sum.is_finite() {
        return Vec::new();
    }
    let delta = (spacing * std::f64::consts::SQRT_2).max((max_sum - min_sum) / MAX_HATCH_LINES);
    let first = (min_sum / delta).floor() * delta;
    let mut result = Vec::new();
    for step in 0..=(MAX_HATCH_LINES as usize + 2) {
        let value = first + step as f64 * delta;
        if value > max_sum + delta {
            break;
        }
        let mut intersections = Vec::new();
        for polygon in rings.iter().filter(|ring| ring.len() >= 3) {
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
        }
        intersections.sort_by(|left, right| {
            (left.0 - left.1)
                .partial_cmp(&(right.0 - right.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for pair in intersections.as_chunks::<2>().0 {
            result.push((pair[0], pair[1]));
        }
    }
    result
}
