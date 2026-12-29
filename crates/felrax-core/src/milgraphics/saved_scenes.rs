use crate::milgraphics::entries::graphic_kind;
use crate::milgraphics::render::parse_color;
use crate::milgraphics::saved_geometry::{
    Mapper, centroid, clean_points, extend_point, midpoint, offset_polyline, perpendicular_point,
    polyline_length, trim_line_end,
};
use crate::milgraphics::{
    BBox, Cp, GraphicKind, MilGraphicOptions, VectorContour, VectorFillRule, VectorLabel,
    VectorLineCap, VectorLineJoin, VectorMilGraphic, VectorPath, VectorRgba, VectorTextAnchor,
    VectorTextBaseline, VectorTextOutline, VectorTextStyle,
};
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};

const TEMPLATE_JSON: &str = include_str!("../../assets/milgraphics/saved_scenes.json");
const TEMPLATE_LINE_WIDTH: f64 = 4.0;
const TEMPLATE_FONT_SIZE: f64 = 16.0;
pub(super) const POINT_TEMPLATE_RADIUS: f64 = 30_600.0;
const ENDPOINT_LABEL_OFFSET_PX: f64 = 12.0;
const MIN_LEGACY_LABEL_RATIO: f64 = 0.5;

#[derive(Debug, Deserialize)]
struct TemplateRoot {
    scenes: Vec<TemplateScene>,
}

#[derive(Debug, Deserialize)]
pub(super) struct TemplateScene {
    name: String,
    #[serde(rename = "type")]
    graphic_type: String,
    pub(super) base: TemplateBase,
    paths: Vec<TemplatePath>,
    labels: Vec<TemplateLabel>,
}

impl TemplateScene {
    pub(super) fn kind(&self) -> GraphicKind {
        graphic_kind(&self.graphic_type)
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct TemplateBase {
    #[serde(rename = "type")]
    pub(super) geometry_type: String,
    #[serde(default)]
    pub(super) point: Option<[f64; 2]>,
    #[serde(default)]
    pub(super) contours: Vec<TemplateContour>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TemplatePath {
    contours: Vec<TemplateContour>,
    stroke_width: Option<f64>,
    dash: Option<Vec<f64>>,
    fill_alpha: Option<f64>,
    #[serde(default)]
    hatch: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct TemplateContour {
    pub(super) points: Vec<[f64; 2]>,
    closed: bool,
}

#[derive(Debug, Deserialize)]
struct TemplateLabel {
    position: [f64; 2],
    text: String,
    size: f64,
    offset: [f32; 2],
}

fn saved_scenes() -> &'static HashMap<String, TemplateScene> {
    static SCENES: OnceLock<HashMap<String, TemplateScene>> = OnceLock::new();
    SCENES.get_or_init(|| {
        let root: TemplateRoot =
            serde_json::from_str(TEMPLATE_JSON).expect("valid saved placement scenes");
        root.scenes
            .into_iter()
            .map(|scene| (scene.name.clone(), scene))
            .collect()
    })
}

pub(crate) fn adjust_labels(graphic: &mut VectorMilGraphic) {
    let ends: Vec<_> = graphic
        .paths
        .iter()
        .flat_map(|path| &path.contours)
        .filter(|contour| contour.points.len() > 1)
        .flat_map(|contour| {
            let points = &contour.points;
            let last = points.len() - 1;
            [(points[0], points[1]), (points[last], points[last - 1])]
        })
        .collect();
    for label in &mut graphic.labels {
        label.size_ratio = label.size_ratio.max(MIN_LEGACY_LABEL_RATIO);
        if label.anchor != VectorTextAnchor::Middle {
            continue;
        }
        let end = ends
            .iter()
            .find(|(end, _)| (end.0 - label.position.0).hypot(end.1 - label.position.1) <= 0.01);
        if let Some((end, inner)) = end {
            let (dx, dy) = (end.0 - inner.0, end.1 - inner.1);
            let length = dx.hypot(dy);
            if length > f64::EPSILON {
                label.offset.0 += (dx / length * ENDPOINT_LABEL_OFFSET_PX) as f32;
                label.offset.1 += (dy / length * ENDPOINT_LABEL_OFFSET_PX) as f32;
            }
        }
    }
}

pub(super) fn instantiate(
    name: &str,
    control_points: &[Cp],
    options: &MilGraphicOptions,
) -> Option<(VectorMilGraphic, BBox)> {
    let scene = saved_scenes().get(name)?;
    let mapper = Mapper::new(scene, control_points)?;
    let stroke = parse_color(&options.stroke).unwrap_or(VectorRgba::BLACK);
    let fill_override = parse_color(&options.fill);
    let mut graphic = VectorMilGraphic::default();
    let mut bounds = BBox::empty();
    for template in &scene.paths {
        let contours = template
            .contours
            .iter()
            .map(|contour| {
                let points = saved_contour(scene, contour, control_points, &mapper);
                for point in &points {
                    bounds.expand(point.0, point.1);
                }
                VectorContour {
                    points,
                    closed: contour.closed,
                }
            })
            .collect();
        let closed = template.contours.iter().any(|contour| contour.closed);
        let fill = if template.hatch || !closed || options.fill.eq_ignore_ascii_case("none") {
            None
        } else if let Some(color) = fill_override {
            Some(VectorRgba {
                a: (options.fill_opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                ..color
            })
        } else {
            template.fill_alpha.map(|alpha| VectorRgba {
                a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
                ..stroke
            })
        };
        graphic.paths.push(VectorPath {
            contours,
            fill,
            fill_rule: VectorFillRule::NonZero,
            stroke: template.stroke_width.map(|_| stroke),
            line_cap: VectorLineCap::Round,
            line_join: VectorLineJoin::Round,
            stroke_width_ratio: template.stroke_width.unwrap_or(TEMPLATE_LINE_WIDTH)
                / TEMPLATE_LINE_WIDTH,
            fixed_width: false,
            dasharray: template.stroke_width.and_then(|width| {
                let dash = template.dash.as_ref()?;
                Some(dash.iter().map(|value| value / width).collect())
            }),
            hatch: template.hatch,
            hatch_style: None,
        });
    }
    for template in &scene.labels {
        let position = mapper.map(template.position);
        bounds.expand(position.0, position.1);
        graphic.labels.push(saved_label(
            position,
            template.text.clone(),
            template.size / TEMPLATE_FONT_SIZE,
            (template.offset[0], template.offset[1]),
        ));
    }
    if let Some(label) = options.label.as_deref().filter(|label| !label.is_empty()) {
        if let Some(primary) = graphic.labels.first_mut() {
            primary.text = label.to_owned();
        } else {
            let position = centroid(control_points);
            bounds.expand(position.0, position.1);
            graphic
                .labels
                .push(saved_label(position, label.to_owned(), 1.0, (0.0, 0.0)));
        }
    }
    bounds.pad(bounds.width().hypot(bounds.height()) * 0.01);
    Some((graphic, bounds))
}

fn saved_contour(
    scene: &TemplateScene,
    contour: &TemplateContour,
    control_points: &[Cp],
    mapper: &Mapper,
) -> Vec<(f64, f64)> {
    let reversed = scene.base.contours.first().and_then(|base| {
        match (scene.base.geometry_type.as_str(), contour.closed) {
            ("Polygon", true) => matching_ring_direction(&base.points, &contour.points),
            ("LineString", false) => matching_path_direction(&base.points, &contour.points),
            _ => None,
        }
    });
    let Some(reversed) = reversed else {
        return contour
            .points
            .iter()
            .map(|&point| mapper.map(point))
            .collect();
    };
    let mut points = clean_points(control_points);
    if contour.closed && points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    if reversed {
        points.reverse();
    }
    points
}

fn saved_label(
    position: (f64, f64),
    text: String,
    size_ratio: f64,
    offset: (f32, f32),
) -> VectorLabel {
    VectorLabel {
        position,
        text,
        color: VectorRgba::BLACK,
        size_ratio,
        offset,
        rotation: 0.0,
        anchor: VectorTextAnchor::Middle,
        baseline: VectorTextBaseline::Central,
        style: VectorTextStyle::default(),
        outline: Some(VectorTextOutline::WHITE),
    }
}

fn matching_path_direction(base: &[[f64; 2]], contour: &[[f64; 2]]) -> Option<bool> {
    if base.len() < 2 || base.len() != contour.len() {
        return None;
    }
    let span = base
        .iter()
        .map(|point| point[0].hypot(point[1]))
        .fold(1.0, f64::max);
    let close = |a: &[f64; 2], b: &[f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) <= span * 1e-6;
    if base.iter().zip(contour).all(|(a, b)| close(a, b)) {
        Some(false)
    } else if base
        .iter()
        .zip(contour.iter().rev())
        .all(|(a, b)| close(a, b))
    {
        Some(true)
    } else {
        None
    }
}

fn matching_ring_direction(base: &[[f64; 2]], contour: &[[f64; 2]]) -> Option<bool> {
    let span = base
        .iter()
        .map(|point| point[0].hypot(point[1]))
        .fold(1.0, f64::max);
    let tolerance = span * 1e-6;
    let close = |a: &[f64; 2], b: &[f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) <= tolerance;
    let open = |ring: &[[f64; 2]]| {
        ring.len() - usize::from(ring.len() > 1 && close(&ring[0], &ring[ring.len() - 1]))
    };
    let count = open(base);
    if count < 3 || count != open(contour) {
        return None;
    }
    for start in 0..count {
        if (0..count).all(|i| close(&base[i], &contour[(start + i) % count])) {
            return Some(false);
        }
        if (0..count).all(|i| close(&base[i], &contour[(start + count - i) % count])) {
            return Some(true);
        }
    }
    None
}

pub(super) fn instantiate_frontal_attack(
    control_points: &[Cp],
    options: &MilGraphicOptions,
) -> Option<(VectorMilGraphic, BBox)> {
    let centerline = clean_points(control_points);
    if centerline.len() < 2 {
        return None;
    }

    let total_length = polyline_length(&centerline);
    if total_length <= f64::EPSILON {
        return None;
    }
    let radius = options
        .stroke_width
        .max(total_length * 0.0125)
        .min(total_length * 0.125);
    let body = trim_line_end(&centerline, radius * 1.5);
    let left = offset_polyline(&body, radius)?;
    let mut right = offset_polyline(&body, -radius)?;

    let last = *body.last()?;
    let previous = body[body.len() - 2];
    let left_last = *left.last()?;
    let left_previous = left[left.len() - 2];
    let right_last = *right.last()?;
    let right_previous = right[right.len() - 2];
    let left_head_base = perpendicular_point(left_last, left_previous, radius)?;
    let right_head_base = perpendicular_point(right_last, right_previous, -radius)?;
    let arrow_tip = extend_point(last, previous, radius * 1.5)?;
    let crossbar_top = perpendicular_point(arrow_tip, last, radius * 3.0)?;
    let crossbar_bottom = perpendicular_point(arrow_tip, last, -radius * 3.0)?;
    right.reverse();

    let stroke = parse_color(&options.stroke).unwrap_or(VectorRgba::BLACK);
    let contours = vec![
        VectorContour {
            points: left,
            closed: false,
        },
        VectorContour {
            points: vec![
                left_last,
                left_head_base,
                arrow_tip,
                right_head_base,
                right_last,
            ],
            closed: false,
        },
        VectorContour {
            points: right,
            closed: false,
        },
        VectorContour {
            points: vec![crossbar_top, crossbar_bottom],
            closed: false,
        },
    ];
    let label_position = midpoint(last, arrow_tip);
    let mut graphic = VectorMilGraphic {
        paths: vec![VectorPath {
            contours,
            fill: None,
            fill_rule: VectorFillRule::NonZero,
            stroke: Some(stroke),
            line_cap: VectorLineCap::Round,
            line_join: VectorLineJoin::Round,
            stroke_width_ratio: 1.0,
            fixed_width: false,
            dasharray: None,
            hatch: false,
            hatch_style: None,
        }],
        labels: vec![VectorLabel {
            position: label_position,
            text: options.label.clone().unwrap_or_else(|| "A".to_owned()),
            color: stroke,
            size_ratio: 1.0,
            offset: (0.0, 0.0),
            rotation: 0.0,
            anchor: VectorTextAnchor::Middle,
            baseline: VectorTextBaseline::Central,
            style: VectorTextStyle::default(),
            outline: Some(VectorTextOutline::WHITE),
        }],
        ..Default::default()
    };
    if graphic.labels[0].text.is_empty() {
        graphic.labels[0].text = "A".to_owned();
    }

    let mut bounds = BBox::empty();
    for path in &graphic.paths {
        for contour in &path.contours {
            for &(x, y) in &contour.points {
                bounds.expand(x, y);
            }
        }
    }
    bounds.expand(label_position.0, label_position.1);
    bounds.pad(radius * 0.5);
    Some((graphic, bounds))
}
