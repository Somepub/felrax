//! Vector handling for the military graphics renderer.

use resvg::usvg::{self, Node, Paint, Tree};
use std::fmt::Write as _;
use tiny_skia::PathSegment;

use crate::{bbox::BBox, text::usvg_fontdb};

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

#[derive(Debug, Clone)]
pub struct VectorContour {
    pub points: Vec<(f64, f64)>,
    pub closed: bool,
}

#[derive(Debug, Clone)]
pub struct VectorPath {
    pub contours: Vec<VectorContour>,
    pub fill: Option<VectorRgba>,
    pub stroke: Option<VectorRgba>,
    pub stroke_width_ratio: f64,
    pub dasharray: Option<Vec<f64>>,
    pub hatch: bool,
}

#[derive(Debug, Clone)]
pub struct VectorLabel {
    pub position: (f64, f64),
    pub text: String,
    pub color: VectorRgba,
    pub size_ratio: f64,
    pub offset: (f32, f32),
}

#[derive(Debug, Clone, Default)]
pub struct VectorMilGraphic {
    pub paths: Vec<VectorPath>,
    pub labels: Vec<VectorLabel>,
}

impl VectorMilGraphic {
    pub fn from_svg(svg: &str, base_stroke_width: f64, base_font_size: f64) -> Option<Self> {
        let options = usvg::Options {
            fontdb: usvg_fontdb(),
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
        let stroke_width = span * 0.0125;
        let font_size = span * 0.06;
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
                let color = css_color(path.stroke.unwrap_or(VectorRgba::BLACK));
                let spacing = span * 0.025;
                let _ = write!(
                    svg,
                    "<pattern id=\"hatch-{index}\" patternUnits=\"userSpaceOnUse\" \
                     width=\"{spacing}\" height=\"{spacing}\" patternTransform=\"rotate(45)\">\
                     <line x1=\"0\" y1=\"0\" x2=\"0\" y2=\"{spacing}\" stroke=\"{color}\" \
                     stroke-opacity=\"0.25\" stroke-width=\"{}\"/></pattern>",
                    stroke_width * 0.5
                );
            }
            svg.push_str("</defs>");
        }
        for (path_index, path) in self.paths.iter().enumerate() {
            for contour in &path.contours {
                if contour.points.len() < 2 {
                    continue;
                }
                let mut data = String::new();
                for (index, point) in contour.points.iter().enumerate() {
                    let command = if index == 0 { 'M' } else { 'L' };
                    let _ = write!(data, "{command} {},{} ", point.0, point.1);
                }
                if contour.closed {
                    data.push('Z');
                }
                let fill = path.fill.map(css_color).unwrap_or_else(|| {
                    if path.hatch && contour.closed {
                        format!("url(#hatch-{path_index})")
                    } else {
                        "none".to_owned()
                    }
                });
                let stroke = path
                    .stroke
                    .map(css_color)
                    .unwrap_or_else(|| "none".to_owned());
                let _ = write!(
                    svg,
                    "<path d=\"{data}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{}\"",
                    stroke_width * path.stroke_width_ratio
                );
                if let Some(dash) = &path.dasharray {
                    let values = dash
                        .iter()
                        .map(|value| format!("{}", value * stroke_width))
                        .collect::<Vec<_>>()
                        .join(",");
                    let _ = write!(svg, " stroke-dasharray=\"{values}\"");
                }
                svg.push_str(" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>");
            }
        }
        for label in &self.labels {
            let _ = write!(
                svg,
                "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"Noto Sans\" \
                 font-weight=\"bold\" font-size=\"{}\" fill=\"{}\">{}</text>",
                label.position.0,
                label.position.1,
                font_size * label.size_ratio,
                css_color(label.color),
                escape_xml(&label.text),
            );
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
                    .map(|stroke| stroke.width().get() as f64 / base_stroke_width)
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
                    stroke,
                    stroke_width_ratio,
                    dasharray,
                    hatch: false,
                });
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
                        .map(|span| span.font_size().get() as f64 / base_font_size)
                        .unwrap_or(1.0);

                    output.labels.push(VectorLabel {
                        position: (point.x as f64, point.y as f64),
                        text: chunk.text().to_owned(),
                        color,
                        size_ratio,
                        offset: (0.0, 0.0),
                    });
                }
            }
            Node::Image(_) => {}
        }
    }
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
    const CURVE_STEPS: usize = 16;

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
                let start = current;
                for step in 1..=CURVE_STEPS {
                    let t = step as f32 / CURVE_STEPS as f32;
                    let mt = 1.0 - t;
                    points.push((
                        (mt * mt * start.x + 2.0 * mt * t * control.x + t * t * end.x) as f64,
                        (mt * mt * start.y + 2.0 * mt * t * control.y + t * t * end.y) as f64,
                    ));
                }
                current = end;
            }
            PathSegment::CubicTo(control_a, control_b, end) => {
                let start = current;
                for step in 1..=CURVE_STEPS {
                    let t = step as f32 / CURVE_STEPS as f32;
                    let mt = 1.0 - t;
                    points.push((
                        (mt * mt * mt * start.x
                            + 3.0 * mt * mt * t * control_a.x
                            + 3.0 * mt * t * t * control_b.x
                            + t * t * t * end.x) as f64,
                        (mt * mt * mt * start.y
                            + 3.0 * mt * mt * t * control_a.y
                            + 3.0 * mt * t * t * control_b.y
                            + t * t * t * end.y) as f64,
                    ));
                }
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
