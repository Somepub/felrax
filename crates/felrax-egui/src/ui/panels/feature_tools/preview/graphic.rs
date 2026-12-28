use eframe::egui::{Pos2, pos2};
use felrax_core::milgraphics::GraphicSidc;

#[derive(Clone)]
pub(super) struct ToolGraphicPath {
    pub(super) points: Vec<Pos2>,
    pub(super) closed: bool,
    pub(super) filled: bool,
    pub(super) stroke_width_ratio: f32,
}

#[derive(Clone)]
pub(super) struct ToolGraphicPreview {
    pub(super) paths: Vec<ToolGraphicPath>,
    pub(super) labels: Vec<ToolGraphicLabel>,
    pub(super) anchor: Option<Pos2>,
}

#[derive(Clone)]
pub(super) struct ToolGraphicLabel {
    pub(super) position: Pos2,
    pub(super) text: String,
    pub(super) size: f32,
}

pub(super) fn build_tool_graphic_preview(sidc: &str) -> Option<ToolGraphicPreview> {
    use felrax_core::milgraphics::{Cp, GraphicKind, MilGraphic as RenderMilGraphic};

    let graphic = GraphicSidc::from_code(sidc)?;
    let points = match graphic.kind() {
        GraphicKind::Point => vec![Cp::new(0.0, 0.0), Cp::new(100.0, 0.0)],
        GraphicKind::Line => vec![
            Cp::new(-100.0, 20.0),
            Cp::new(0.0, -20.0),
            Cp::new(100.0, 20.0),
        ],
        GraphicKind::Area => vec![
            Cp::new(0.0, -100.0),
            Cp::new(95.0, -31.0),
            Cp::new(59.0, 81.0),
            Cp::new(-59.0, 81.0),
            Cp::new(-95.0, -31.0),
        ],
    };
    let rendered = RenderMilGraphic::new(sidc, points);
    let vector = rendered.as_vector()?;
    let mut min = (f64::INFINITY, f64::INFINITY);
    let mut max = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for point in vector
        .paths
        .iter()
        .flat_map(|path| path.contours.iter())
        .flat_map(|contour| contour.points.iter())
    {
        if point.0.is_finite() && point.1.is_finite() {
            min.0 = min.0.min(point.0);
            min.1 = min.1.min(point.1);
            max.0 = max.0.max(point.0);
            max.1 = max.1.max(point.1);
        }
    }
    if graphic.is_task_point() {
        for label in &vector.labels {
            let size = 16. * label.size_ratio;
            let half_width = size * label.text.chars().count() as f64 * 0.35;
            min.0 = min.0.min(label.position.0 - half_width);
            max.0 = max.0.max(label.position.0 + half_width);
            min.1 = min.1.min(label.position.1 - size);
            max.1 = max.1.max(label.position.1);
        }
    }
    if !min.0.is_finite() || !min.1.is_finite() || !max.0.is_finite() || !max.1.is_finite() {
        return None;
    }
    let width = max.0 - min.0;
    let height = max.1 - min.1;
    let largest_span = width.max(height);
    if !largest_span.is_finite() || largest_span <= f64::EPSILON {
        return None;
    }

    const PREVIEW_INSET: f32 = 0.08;
    let scale = (1.0 - PREVIEW_INSET * 2.0) / largest_span as f32;
    let center_x = (min.0 + max.0) as f32 * 0.5;
    let center_y = (min.1 + max.1) as f32 * 0.5;
    let anchor = graphic
        .is_task_point()
        .then(|| pos2(0.5 - center_x * scale, 0.5 - center_y * scale));
    let labels = if graphic.is_task_point() {
        vector
            .labels
            .iter()
            .map(|label| ToolGraphicLabel {
                position: pos2(
                    0.5 + (label.position.0 as f32 - center_x) * scale,
                    0.5 + (label.position.1 as f32 - center_y) * scale,
                ),
                text: label.text.clone(),
                size: (16. * label.size_ratio) as f32 * scale,
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut paths = Vec::new();
    for path in vector.paths {
        for contour in path.contours {
            let filled = path.fill.is_some() && contour.closed && is_convex(&contour.points);
            paths.push(ToolGraphicPath {
                points: contour
                    .points
                    .into_iter()
                    .map(|point| {
                        pos2(
                            0.5 + (point.0 as f32 - center_x) * scale,
                            0.5 + (point.1 as f32 - center_y) * scale,
                        )
                    })
                    .collect(),
                closed: contour.closed,
                filled,
                stroke_width_ratio: path.stroke_width_ratio as f32,
            });
        }
    }
    (!paths.is_empty()).then_some(ToolGraphicPreview {
        paths,
        labels,
        anchor,
    })
}

fn is_convex(points: &[(f64, f64)]) -> bool {
    if points.len() < 3 {
        return false;
    }
    let mut sign = 0.0_f64;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        let c = points[(index + 2) % points.len()];
        let cross = (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0);
        if cross.abs() <= f64::EPSILON {
            continue;
        }
        if sign != 0.0 && sign.signum() != cross.signum() {
            return false;
        }
        sign = cross;
    }
    sign != 0.0
}
