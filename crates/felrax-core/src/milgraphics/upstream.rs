//! Upstream handling for the military graphics renderer.

mod geometry;

use super::{
    BBox, Cp, MilGraphicOptions, VectorContour, VectorLabel, VectorMilGraphic, VectorPath,
    VectorRgba, catalog::GraphicKind,
};

use geometry::{
    Mapper, centroid, clean_points, extend_point, midpoint, offset_polyline, parse_color,
    perpendicular_point, polyline_length, trim_line_end,
};
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};

const TEMPLATE_JSON: &str = include_str!("upstream_templates.json");
const TEMPLATE_LINE_WIDTH: f64 = 4.0;
const TEMPLATE_FONT_SIZE: f64 = 16.0;
const POINT_TEMPLATE_RADIUS: f64 = 30_600.0;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TemplateRoot {
    scenes: Vec<TemplateScene>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TemplateScene {
    pub name: String,
    pub display_name: String,
    #[allow(dead_code)]
    pub label: String,
    #[serde(rename = "type")]
    graphic_type: String,
    placement: TemplatePlacement,
    base: TemplateBase,
    paths: Vec<TemplatePath>,
    labels: Vec<TemplateLabel>,
    #[serde(skip)]
    pub code: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TemplatePlacement {
    kind: String,
    min_points: usize,
    max_points: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct TemplateBase {
    #[serde(rename = "type")]
    geometry_type: String,
    #[serde(default)]
    point: Option<[f64; 2]>,
    #[serde(default)]
    contours: Vec<TemplateContour>,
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
struct TemplateContour {
    points: Vec<[f64; 2]>,
    closed: bool,
}

#[derive(Debug, Deserialize)]
struct TemplateLabel {
    position: [f64; 2],
    text: String,
    size: f64,
    offset: [f32; 2],
}

impl TemplateScene {
    pub fn kind(&self) -> GraphicKind {
        match self.graphic_type.as_str() {
            "Polygon" => GraphicKind::Area,
            "Point" => GraphicKind::Point,
            _ => GraphicKind::Line,
        }
    }

    pub fn placement(&self) -> super::PlacementSpec {
        super::PlacementSpec {
            kind: match self.placement.kind.as_str() {
                "polygon" => super::PlacementKind::Polygon,
                "rectangle" => super::PlacementKind::Rectangle,
                "centerRadius" => super::PlacementKind::CenterRadius,
                _ => super::PlacementKind::Path,
            },
            min_points: self.placement.min_points,
            max_points: self.placement.max_points,
        }
    }
}

fn root() -> &'static TemplateRoot {
    static ROOT: OnceLock<TemplateRoot> = OnceLock::new();
    ROOT.get_or_init(|| {
        let Ok(mut root) = serde_json::from_str::<TemplateRoot>(TEMPLATE_JSON) else {
            log::error!("embedded tactical graphic templates are invalid");
            return TemplateRoot { scenes: Vec::new() };
        };
        for scene in &mut root.scenes {
            scene.code = format!("TG:{}", scene.name);
        }
        root
    })
}

pub(crate) fn scene(index: u16) -> &'static TemplateScene {
    &root().scenes[index as usize]
}

pub(crate) fn scene_index(name: &str) -> Option<u16> {
    static INDEX: OnceLock<HashMap<String, u16>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            root()
                .scenes
                .iter()
                .enumerate()
                .map(|(index, scene)| (scene.name.to_ascii_lowercase(), index as u16))
                .collect()
        })
        .get(&name.to_ascii_lowercase())
        .copied()
}

#[cfg(test)]
pub(crate) fn template_label_count(index: u16) -> usize {
    scene(index).labels.len()
}

pub(crate) fn instantiate(
    index: u16,
    control_points: &[Cp],
    options: &MilGraphicOptions,
) -> Option<(VectorMilGraphic, BBox)> {
    let scene = scene(index);
    if scene.name == "FrontalAttack" {
        return instantiate_frontal_attack(control_points, options);
    }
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
                let points = contour
                    .points
                    .iter()
                    .map(|point| mapper.map(*point))
                    .inspect(|point| bounds.expand(point.0, point.1))
                    .collect();
                VectorContour {
                    points,
                    closed: contour.closed,
                }
            })
            .collect();
        let has_closed_contour = template.contours.iter().any(|contour| contour.closed);
        let fill = if template.hatch {
            None
        } else if let Some(mut color) = fill_override.filter(|_| has_closed_contour) {
            color.a = (options.fill_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
            Some(color)
        } else {
            template.fill_alpha.map(|alpha| {
                let mut color = fill_override.unwrap_or(stroke);
                color.a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
                color
            })
        };
        let dasharray = template.stroke_width.and_then(|width| {
            template
                .dash
                .as_ref()
                .map(|values| values.iter().map(|value| value / width).collect())
        });
        graphic.paths.push(VectorPath {
            contours,
            fill,
            stroke: template.stroke_width.map(|_| stroke),
            stroke_width_ratio: template.stroke_width.unwrap_or(TEMPLATE_LINE_WIDTH)
                / TEMPLATE_LINE_WIDTH,
            dasharray,
            hatch: template.hatch,
        });
    }

    for template in &scene.labels {
        let position = mapper.map(template.position);
        bounds.expand(position.0, position.1);
        graphic.labels.push(VectorLabel {
            position,
            text: template.text.clone(),
            color: VectorRgba::BLACK,
            size_ratio: template.size / TEMPLATE_FONT_SIZE,
            offset: (template.offset[0], template.offset[1]),
        });
    }

    if let Some(label) = options.label.as_deref().filter(|label| !label.is_empty()) {
        if let Some(primary) = graphic.labels.first_mut() {
            primary.text = label.to_owned();
        } else {
            let position = centroid(control_points);
            bounds.expand(position.0, position.1);
            graphic.labels.push(VectorLabel {
                position,
                text: label.to_owned(),
                color: VectorRgba::BLACK,
                size_ratio: 1.0,
                offset: (0.0, 0.0),
            });
        }
    }

    bounds.pad(bounds.width().hypot(bounds.height()) * 0.01);
    Some((graphic, bounds))
}

fn instantiate_frontal_attack(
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
            stroke: Some(stroke),
            stroke_width_ratio: 1.0,
            dasharray: None,
            hatch: false,
        }],
        labels: vec![VectorLabel {
            position: label_position,
            text: options.label.clone().unwrap_or_else(|| "A".to_owned()),
            color: stroke,
            size_ratio: 1.0,
            offset: (0.0, 0.0),
        }],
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
