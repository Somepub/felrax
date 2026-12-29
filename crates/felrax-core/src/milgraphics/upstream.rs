//! Upstream handling for the military graphics renderer.

mod geometry;

use crate::milgraphics::{
    BBox, Cp, GraphicKind, MilGraphicOptions, PlacementKind, PlacementSpec, VectorContour,
    VectorFillRule, VectorHatch, VectorLabel, VectorLineCap, VectorLineJoin, VectorMilGraphic,
    VectorPaint, VectorPath, VectorRgba, VectorTextAnchor, VectorTextBaseline, VectorTextOutline,
    VectorTextStyle,
};

use geometry::{
    Mapper, centroid, clean_points, extend_point, midpoint, offset_polyline, parse_color,
    perpendicular_point, polyline_length, trim_line_end,
};
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock};

const TEMPLATE_JSON: &str = include_str!("upstream_templates.json");
const ADDITIONS_JSON: &str = include_str!("upstream_additions.json");
const TEMPLATE_LINE_WIDTH: f64 = 4.0;
const TEMPLATE_FONT_SIZE: f64 = 16.0;
const POINT_TEMPLATE_RADIUS: f64 = 30_600.0;

#[derive(Debug, Deserialize)]
struct LabelStyle {
    anchor: VectorTextAnchor,
    offset: [f32; 2],
}

fn label_styles(name: &str) -> Option<&'static [LabelStyle]> {
    static STYLES: OnceLock<HashMap<String, Vec<LabelStyle>>> = OnceLock::new();
    STYLES
        .get_or_init(|| {
            let styles: HashMap<String, Vec<LabelStyle>> =
                serde_json::from_str(include_str!("upstream_label_styles.json"))
                    .expect("valid upstream label styles");
            styles
        })
        .get(name)
        .map(Vec::as_slice)
}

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
    #[serde(default)]
    paint_order: Vec<VectorPaint>,
    #[serde(default)]
    screen_resolution: Option<f64>,
    #[serde(default)]
    screen_scale: Option<f64>,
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
    #[serde(default)]
    stroke_color: Option<String>,
    #[serde(default)]
    fill_color: Option<String>,
    #[serde(default)]
    line_cap: Option<String>,
    #[serde(default)]
    line_join: Option<String>,
    #[serde(default)]
    fill_rule: Option<String>,
    #[serde(default)]
    hatch_style: Option<TemplateHatch>,
}

#[derive(Debug, Deserialize)]
struct TemplateHatch {
    color: String,
    size: f64,
    width: f64,
    cross: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TemplateContour {
    points: Vec<[f64; 2]>,
    closed: bool,
    #[serde(default)]
    screen_offsets: Option<Vec<[f64; 2]>>,
    #[serde(default)]
    scale_offsets: Option<Vec<[f64; 2]>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TemplateLabel {
    position: [f64; 2],
    text: String,
    size: f64,
    offset: [f32; 2],
    #[serde(default)]
    rotation: f32,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    font_family: Option<String>,
    #[serde(default)]
    font_weight: Option<u16>,
    #[serde(default)]
    font_style: Option<String>,
    #[serde(default)]
    halo_color: Option<String>,
    #[serde(default)]
    halo_width: Option<f64>,
    #[serde(default)]
    baseline: Option<String>,
    #[serde(default)]
    anchor: Option<VectorTextAnchor>,
    #[serde(default)]
    screen_offset: Option<[f64; 2]>,
    #[serde(default)]
    screen_size: Option<[f64; 2]>,
    #[serde(default)]
    screen_size_max: Option<f64>,
    #[serde(default)]
    max_resolution: Option<f64>,
    #[serde(default)]
    rotation_mode: Option<LabelRotation>,
    #[serde(default)]
    scale_offset: Option<[f64; 2]>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum LabelRotation {
    Follow,
    Upright,
}

impl TemplateScene {
    pub fn kind(&self) -> GraphicKind {
        match self.graphic_type.as_str() {
            "Polygon" => GraphicKind::Area,
            "Point" => GraphicKind::Point,
            _ => GraphicKind::Line,
        }
    }

    pub fn placement(&self) -> PlacementSpec {
        PlacementSpec {
            kind: match self.placement.kind.as_str() {
                "polygon" => PlacementKind::Polygon,
                "rectangle" => PlacementKind::Rectangle,
                "centerRadius" => PlacementKind::CenterRadius,
                _ => PlacementKind::Path,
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
        let additions: TemplateRoot =
            serde_json::from_str(ADDITIONS_JSON).expect("valid upstream additions");
        // Keep the original indices stable when replacing compatible scenes.
        let indices: HashMap<_, _> = root
            .scenes
            .iter()
            .enumerate()
            .map(|(index, scene)| (scene.name.clone(), index))
            .collect();
        for scene in additions.scenes {
            if let Some(&index) = indices.get(&scene.name) {
                root.scenes[index] = scene;
            } else {
                root.scenes.push(scene);
            }
        }
        for scene in &mut root.scenes {
            scene.code = format!("TG:{}", scene.name);
        }
        root
    })
}

pub(crate) fn scene(index: u16) -> &'static TemplateScene {
    &root().scenes[index as usize]
}

#[cfg(any(feature = "milgraphics", test))]
pub(crate) fn has_screen_offsets(index: u16) -> bool {
    let scene = scene(index);
    scene.screen_resolution.is_some()
        && (scene
            .paths
            .iter()
            .flat_map(|path| &path.contours)
            .any(|contour| contour.screen_offsets.is_some())
            || scene
                .labels
                .iter()
                .any(|label| label.screen_offset.is_some() || label.screen_size.is_some()))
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

#[cfg(test)]
pub(crate) fn template_control_points(index: u16) -> Vec<Cp> {
    control_points_for_scene(scene(index))
}

#[cfg(test)]
fn control_points_for_scene(scene: &TemplateScene) -> Vec<Cp> {
    let base = &scene.base;
    if base.geometry_type == "Point"
        || (scene.kind() == GraphicKind::Point && base.contours.is_empty())
    {
        let [x, y] = base.point.unwrap_or([0.0, 0.0]);
        return vec![Cp::new(x, y), Cp::new(x + POINT_TEMPLATE_RADIUS, y)];
    }
    let mut points = base
        .contours
        .first()
        .map(|contour| {
            contour
                .points
                .iter()
                .map(|&[x, y]| Cp::new(x, y))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if points.len() > 1
        && points
            .first()
            .zip(points.last())
            .is_some_and(|(a, b)| a.x == b.x && a.y == b.y)
    {
        points.pop();
    }
    points
}

pub(crate) fn instantiate(
    index: u16,
    control_points: &[Cp],
    options: &MilGraphicOptions,
) -> Option<(VectorMilGraphic, BBox)> {
    instantiate_at_resolution(index, control_points, options, None)
}

pub(crate) fn instantiate_at_resolution(
    index: u16,
    control_points: &[Cp],
    options: &MilGraphicOptions,
    resolution: Option<f64>,
) -> Option<(VectorMilGraphic, BBox)> {
    let scene = scene(index);
    // Preserve the legacy multi-vertex placement while using the reference
    // scene for its three-control-point placement.
    if scene.name == "FrontalAttack" && control_points.len() != 3 {
        return instantiate_frontal_attack(control_points, options);
    }
    if let Some(result) = instantiate_scene(scene, control_points, options, resolution) {
        return Some(result);
    }
    // Older saved objects can still use their original placement contract.
    instantiate_scene(
        legacy_scenes().get(&scene.name)?,
        control_points,
        options,
        resolution,
    )
}

fn legacy_scenes() -> &'static HashMap<String, TemplateScene> {
    static LEGACY: OnceLock<HashMap<String, TemplateScene>> = OnceLock::new();
    LEGACY.get_or_init(|| {
        let root: TemplateRoot = serde_json::from_str(TEMPLATE_JSON).expect("valid legacy scenes");
        root.scenes
            .into_iter()
            .map(|scene| (scene.name.clone(), scene))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use crate::milgraphics::MilGraphicOptions;
    use crate::milgraphics::upstream::{
        POINT_TEMPLATE_RADIUS, control_points_for_scene, has_screen_offsets, instantiate,
        instantiate_scene, legacy_scenes, scene, scene_index,
    };

    #[test]
    fn legacy_scenes_remain_available_for_old_placements() {
        let mut checked = 0;
        for (name, alternative) in legacy_scenes() {
            let points = control_points_for_scene(alternative);
            let options = MilGraphicOptions::default();
            let (reference, _) = instantiate_scene(alternative, &points, &options, None)
                .unwrap_or_else(|| panic!("Invalid reference placement for {name}"));
            assert!(
                !reference.paths.is_empty() || !reference.labels.is_empty(),
                "{name}"
            );
            checked += 1;
            let index = scene_index(name).unwrap();
            if name != "FrontalAttack"
                && crate::milgraphics::upstream::geometry::Mapper::new(scene(index), &points)
                    .is_none()
            {
                let (rendered, _) = instantiate(index, &points, &options).unwrap();
                assert_eq!(rendered.paths.len(), reference.paths.len(), "{name}");
            }
        }
        assert_eq!(checked, 199);
    }

    #[test]
    fn sampled_screen_offsets_reconstruct_the_baseline() {
        let mut checked = 0;
        for index in 0..326 {
            if !has_screen_offsets(index) {
                continue;
            }
            let template = scene(index);
            let mut points = control_points_for_scene(template);
            let scale = template.screen_scale.unwrap();
            if template.base.geometry_type == "Point" && points.len() == 2 {
                points[1].x = points[0].x + POINT_TEMPLATE_RADIUS / scale;
            }
            let options = MilGraphicOptions::default();
            let static_scene = instantiate_scene(template, &points, &options, None)
                .unwrap()
                .0;
            let dynamic_scene =
                instantiate_scene(template, &points, &options, template.screen_resolution)
                    .unwrap()
                    .0;
            for (a, b) in static_scene.paths.iter().zip(&dynamic_scene.paths) {
                for (a, b) in a.contours.iter().zip(&b.contours) {
                    for (&a, &b) in a.points.iter().zip(&b.points) {
                        assert!(
                            (a.0 - b.0).hypot(a.1 - b.1) < 0.01,
                            "{}: {a:?} {b:?}",
                            template.name
                        );
                    }
                }
            }
            for (a, b) in static_scene.labels.iter().zip(&dynamic_scene.labels) {
                assert!(
                    (a.size_ratio - b.size_ratio).abs() < 1e-5,
                    "{}",
                    template.name
                );
                assert!(
                    (a.position.0 - b.position.0).hypot(a.position.1 - b.position.1) < 0.01,
                    "{}",
                    template.name
                );
            }
            checked += 1;
        }
        assert!(checked > 0);
    }

    #[test]
    fn point_label_size_and_visibility_follow_reference_zoom() {
        let template = scene(scene_index("DefendedAreaEllipse").unwrap());
        let mut points = control_points_for_scene(template);
        points[1].x = points[0].x + POINT_TEMPLATE_RADIUS / template.screen_scale.unwrap();
        let options = MilGraphicOptions::default();
        let at = |resolution| {
            instantiate_scene(template, &points, &options, Some(resolution))
                .unwrap()
                .0
        };
        let close = at(16.0);
        assert!((close.labels[0].size_ratio - 1.0).abs() < 0.001);
        let far = at(50.0);
        assert!((far.labels[0].size_ratio * 16.0 - 10.29).abs() < 0.05);
        let hidden = at(100.0);
        assert!(hidden.labels.is_empty());
        assert!(
            hidden
                .ordered_paints()
                .all(|paint| !matches!(paint, crate::milgraphics::VectorPaint::Label(_)))
        );
    }
    #[test]
    fn line_labels_rotate_with_their_geometry_when_required() {
        let template = scene(scene_index("PhaseLine").unwrap());
        let angle: f64 = 0.37;
        let (sin, cos) = angle.sin_cos();
        let points: Vec<_> = control_points_for_scene(template)
            .into_iter()
            .map(|p| crate::milgraphics::Cp::new(p.x * cos - p.y * sin, p.x * sin + p.y * cos))
            .collect();
        let (graphic, _) =
            instantiate_scene(template, &points, &MilGraphicOptions::default(), None).unwrap();
        assert!((f64::from(graphic.labels[0].rotation) + angle).abs() < 0.001);
    }

    #[test]
    fn nonuniform_lines_keep_their_control_vertices() {
        let mapper = crate::milgraphics::upstream::geometry::Mapper::Line {
            template: vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)],
            target: vec![(0.0, 0.0), (5.0, 4.0), (20.0, 12.0)],
            scale: 1.0,
        };
        assert_eq!(mapper.map([0.0, 0.0]), (0.0, 0.0));
        assert_eq!(mapper.map([10.0, 0.0]), (5.0, 4.0));
        assert_eq!(mapper.map([10.0, 10.0]), (20.0, 12.0));
        assert_eq!(mapper.map([5.0, 0.0]), (2.5, 2.0));
    }
}

fn instantiate_scene(
    scene: &TemplateScene,
    control_points: &[Cp],
    options: &MilGraphicOptions,
    resolution: Option<f64>,
) -> Option<(VectorMilGraphic, BBox)> {
    let mapper = Mapper::new(scene, control_points)?;
    let stroke_override = parse_color(&options.stroke);
    let stroke = stroke_override.unwrap_or(VectorRgba::BLACK);
    let fill_override = parse_color(&options.fill);
    let mut graphic = VectorMilGraphic::default();
    let mut bounds = BBox::empty();
    let screen = resolution
        .filter(|r| r.is_finite() && *r > 0.0)
        .and_then(|r| Some((r, scene.screen_resolution?, scene.screen_scale?)));

    for template in &scene.paths {
        let contours = template
            .contours
            .iter()
            .map(|contour| {
                // An outline must follow the actual input vertices.
                // Mapping only the template vertices can omit corners in the input.
                let boundary = scene
                    .base
                    .contours
                    .first()
                    .filter(|_| screen.is_none() || contour.screen_offsets.is_none())
                    .and_then(
                        |base| match (scene.base.geometry_type.as_str(), contour.closed) {
                            ("Polygon", true) => {
                                matching_ring_direction(&base.points, &contour.points)
                            }
                            ("LineString", false) => {
                                matching_path_direction(&base.points, &contour.points)
                            }
                            _ => None,
                        },
                    );
                let points = match boundary {
                    Some(reversed) => {
                        let mut points = clean_points(control_points);
                        if contour.closed && points.len() > 1 && points.first() == points.last() {
                            points.pop();
                        }
                        if reversed {
                            points.reverse();
                        }
                        points
                    }
                    None => contour
                        .points
                        .iter()
                        .enumerate()
                        .map(|(index, point)| {
                            let fixed = contour
                                .scale_offsets
                                .as_ref()
                                .and_then(|offsets| offsets.get(index))
                                .copied();
                            if let Some((resolution, sample_resolution, sample_scale)) = screen
                                && let Some(offset) = contour
                                    .screen_offsets
                                    .as_ref()
                                    .and_then(|offsets| offsets.get(index))
                            {
                                mapper.map_screen(
                                    *point,
                                    *offset,
                                    sample_resolution,
                                    sample_scale,
                                    resolution,
                                    fixed,
                                )
                            } else {
                                mapper.map_fixed(*point, fixed)
                            }
                        })
                        .collect(),
                };
                for point in &points {
                    bounds.expand(point.0, point.1);
                }
                VectorContour {
                    points,
                    closed: contour.closed,
                }
            })
            .collect();
        let has_closed_contour = template.contours.iter().any(|contour| contour.closed);
        let fill =
            if template.hatch || !has_closed_contour || options.fill.eq_ignore_ascii_case("none") {
                None
            } else if let Some(mut color) = fill_override {
                color.a = (options.fill_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                Some(color)
            } else {
                template.fill_alpha.map(|alpha| {
                    let mut color = template
                        .fill_color
                        .as_deref()
                        .and_then(parse_color)
                        .unwrap_or(stroke);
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
            fill_rule: if template.fill_rule.as_deref() == Some("evenOdd") {
                VectorFillRule::EvenOdd
            } else {
                VectorFillRule::NonZero
            },
            stroke: template.stroke_width.map(|_| {
                stroke_override
                    .or_else(|| template.stroke_color.as_deref().and_then(parse_color))
                    .unwrap_or(stroke)
            }),
            line_cap: match template.line_cap.as_deref() {
                Some("butt") => VectorLineCap::Butt,
                Some("square") => VectorLineCap::Square,
                _ => VectorLineCap::Round,
            },
            line_join: match template.line_join.as_deref() {
                Some("miter") => VectorLineJoin::Miter,
                Some("miter-clip") => VectorLineJoin::MiterClip,
                Some("bevel") => VectorLineJoin::Bevel,
                _ => VectorLineJoin::Round,
            },
            stroke_width_ratio: template.stroke_width.unwrap_or(TEMPLATE_LINE_WIDTH)
                / TEMPLATE_LINE_WIDTH,
            dasharray,
            hatch: template.hatch,
            hatch_style: template.hatch_style.as_ref().and_then(|style| {
                Some(VectorHatch {
                    color: parse_color(&style.color)?,
                    size: style.size,
                    width: style.width,
                    cross: style.cross,
                })
            }),
        });
    }

    let styles = label_styles(&scene.name).filter(|styles| styles.len() == scene.labels.len());
    let mut label_indices = Vec::with_capacity(scene.labels.len());
    for (index, template) in scene.labels.iter().enumerate() {
        if let Some((resolution, _, sample_scale)) = screen
            && let Some(max_resolution) = template.max_resolution
            && resolution > max_resolution * mapper.world_scale() * sample_scale
        {
            label_indices.push(None);
            continue;
        }
        label_indices.push(Some(graphic.labels.len()));
        let position = if let Some((resolution, sample_resolution, sample_scale)) = screen
            && let Some(offset) = template.screen_offset
        {
            mapper.map_screen(
                template.position,
                offset,
                sample_resolution,
                sample_scale,
                resolution,
                template.scale_offset,
            )
        } else {
            mapper.map_fixed(template.position, template.scale_offset)
        };
        bounds.expand(position.0, position.1);
        let style = styles.map(|styles| &styles[index]);
        graphic.labels.push(VectorLabel {
            position,
            text: template.text.clone(),
            color: template
                .color
                .as_deref()
                .and_then(parse_color)
                .unwrap_or(VectorRgba::BLACK),
            size_ratio: if let Some((resolution, _, sample_scale)) = screen
                && let Some([world_size, pixel_size]) = template.screen_size
            {
                let size =
                    world_size * mapper.world_scale() * sample_scale / resolution + pixel_size;
                size.clamp(f64::EPSILON, template.screen_size_max.unwrap_or(4096.0))
                    / TEMPLATE_FONT_SIZE
            } else {
                template.size / TEMPLATE_FONT_SIZE
            },
            offset: if template.anchor.is_some() {
                (template.offset[0], template.offset[1])
            } else {
                style
                    .map(|style| (style.offset[0], style.offset[1]))
                    .unwrap_or((template.offset[0], template.offset[1]))
            },
            rotation: match template.rotation_mode {
                None => template.rotation,
                Some(mode) => {
                    let rotation =
                        f64::from(template.rotation) - mapper.rotation_at(template.position);
                    match mode {
                        LabelRotation::Follow => rotation as f32,
                        LabelRotation::Upright => {
                            ((rotation + std::f64::consts::FRAC_PI_2)
                                .rem_euclid(std::f64::consts::PI)
                                - std::f64::consts::FRAC_PI_2) as f32
                        }
                    }
                }
            },
            anchor: template
                .anchor
                .or_else(|| style.map(|style| style.anchor))
                .unwrap_or_default(),
            baseline: match template.baseline.as_deref() {
                Some("top" | "hanging") => VectorTextBaseline::Hanging,
                Some("bottom" | "alphabetic") => VectorTextBaseline::Alphabetic,
                _ => VectorTextBaseline::Central,
            },
            style: VectorTextStyle {
                family: template
                    .font_family
                    .clone()
                    .unwrap_or_else(|| "Noto Sans".into()),
                weight: template.font_weight.unwrap_or(700),
                style: match template.font_style.as_deref() {
                    Some("italic") => crate::milgraphics::VectorFontStyle::Italic,
                    Some("oblique") => crate::milgraphics::VectorFontStyle::Oblique,
                    _ => crate::milgraphics::VectorFontStyle::Normal,
                },
            },
            outline: if template.font_family.is_some() {
                template
                    .halo_color
                    .as_deref()
                    .and_then(parse_color)
                    .map(|color| VectorTextOutline {
                        color,
                        width_ratio: template.halo_width.unwrap_or(0.0) / TEMPLATE_FONT_SIZE,
                        behind_fill: true,
                    })
            } else {
                Some(VectorTextOutline::WHITE)
            },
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
                rotation: 0.0,
                anchor: VectorTextAnchor::Middle,
                baseline: VectorTextBaseline::Central,
                style: VectorTextStyle::default(),
                outline: Some(VectorTextOutline::WHITE),
            });
        }
    }

    graphic.paint_order = scene
        .paint_order
        .iter()
        .filter_map(|paint| match *paint {
            VectorPaint::Path(index) => Some(VectorPaint::Path(index)),
            VectorPaint::Label(index) => label_indices
                .get(index)
                .copied()
                .flatten()
                .map(VectorPaint::Label),
        })
        .collect();
    bounds.pad(bounds.width().hypot(bounds.height()) * 0.01);
    Some((graphic, bounds))
}

/// Match an entire open path to the input line, allowing reversed order.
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

/// Return the direction of a contour that coincides with the base polygon.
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
            fill_rule: VectorFillRule::NonZero,
            stroke: Some(stroke),
            line_cap: VectorLineCap::Round,
            line_join: VectorLineJoin::Round,
            stroke_width_ratio: 1.0,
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
