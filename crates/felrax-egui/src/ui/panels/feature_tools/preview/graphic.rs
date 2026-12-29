use eframe::egui::{Pos2, pos2};
use felrax_core::milgraphics::{
    GraphicSidc, VectorFillRule, VectorHatch, VectorPath, VectorTextAnchor,
};

#[derive(Clone)]
pub(super) struct ToolGraphicPath {
    pub(super) points: Vec<Pos2>,
    pub(super) closed: bool,
    pub(super) fill_triangles: Vec<[Pos2; 3]>,
    pub(super) stroke_width_ratio: f32,
    pub(super) has_stroke: bool,
    pub(super) dasharray: Option<Vec<f32>>,
    pub(super) hatch: Option<(VectorHatch, Vec<Vec<Pos2>>)>,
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
    pub(super) anchor: VectorTextAnchor,
    pub(super) offset: (f32, f32),
    pub(super) rotation: f32,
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
            min.1 = min.1.min(label.position.1);
            max.1 = max.1.max(label.position.1 + size);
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
        .then(|| pos2(0.5 - center_x * scale, 0.5 + center_y * scale));
    let labels = if graphic.is_task_point() {
        vector
            .labels
            .iter()
            .map(|label| ToolGraphicLabel {
                position: pos2(
                    0.5 + (label.position.0 as f32 - center_x) * scale,
                    0.5 + (center_y - label.position.1 as f32) * scale,
                ),
                text: label.text.clone(),
                size: (16. * label.size_ratio) as f32 * scale,
                anchor: label.anchor,
                offset: label.offset,
                rotation: label.rotation,
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut paths = Vec::new();
    for path in vector.paths {
        let transform = |point: (f64, f64)| {
            pos2(
                0.5 + (point.0 as f32 - center_x) * scale,
                0.5 + (center_y - point.1 as f32) * scale,
            )
        };
        let mut fill_triangles = if path.fill.is_some() {
            tessellate_fill(&path, transform)
        } else {
            Vec::new()
        };
        let mut hatch = path.hatch_style.filter(|_| path.hatch).map(|style| {
            let rings = path
                .contours
                .iter()
                .filter(|contour| contour.closed)
                .map(|contour| contour.points.iter().copied().map(transform).collect())
                .collect();
            (style, rings)
        });
        for contour in path.contours {
            paths.push(ToolGraphicPath {
                points: contour.points.into_iter().map(transform).collect(),
                closed: contour.closed,
                fill_triangles: std::mem::take(&mut fill_triangles),
                stroke_width_ratio: path.stroke_width_ratio as f32,
                has_stroke: path.stroke.is_some(),
                dasharray: path
                    .dasharray
                    .as_ref()
                    .map(|values| values.iter().map(|&value| value as f32).collect()),
                hatch: hatch.take(),
            });
        }
    }
    (!paths.is_empty()).then_some(ToolGraphicPreview {
        paths,
        labels,
        anchor,
    })
}

/// Split a screen-space polyline into visible dash segments, carrying the
/// pattern across vertices and the closing edge.
pub(super) fn dashed_segments(
    points: &[Pos2],
    closed: bool,
    pattern: &[f32],
    width: f32,
) -> Vec<[Pos2; 2]> {
    if points.len() < 2 || !width.is_finite() || width <= 0.0 {
        return Vec::new();
    }
    let mut lengths: Vec<f32> = pattern.iter().map(|value| value * width).collect();
    if lengths.is_empty()
        || lengths
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return Vec::new();
    }
    if lengths.len() % 2 != 0 {
        lengths.extend_from_within(..);
    }
    let mut segments = Vec::new();
    let mut index = 0;
    let mut remaining = lengths[0];
    let edges = points.windows(2).map(|pair| (pair[0], pair[1]));
    let closing = closed.then(|| (points[points.len() - 1], points[0]));
    for (start, end) in edges.chain(closing) {
        let length = start.distance(end);
        if !length.is_finite() || length <= f32::EPSILON {
            continue;
        }
        let mut distance = 0.0;
        while distance < length {
            // Bound work for malformed or very small dash patterns.
            if segments.len() >= 8192 {
                return segments;
            }
            let step = remaining.min(length - distance);
            let next = distance + step;
            if next <= distance {
                return segments;
            }
            if index % 2 == 0 {
                segments.push([
                    start.lerp(end, distance / length),
                    start.lerp(end, next / length),
                ]);
            }
            distance = next;
            remaining -= step;
            if remaining <= f32::EPSILON {
                index = (index + 1) % lengths.len();
                remaining = lengths[index];
            }
        }
    }
    segments
}

fn tessellate_fill(path: &VectorPath, transform: impl Fn((f64, f64)) -> Pos2) -> Vec<[Pos2; 3]> {
    use lyon::math::point;
    use lyon::path::{FillRule, Path};
    use lyon::tessellation::{
        BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers,
    };

    let mut builder = Path::builder();
    for contour in path
        .contours
        .iter()
        .filter(|contour| contour.points.len() >= 3)
    {
        let mut points = contour.points.iter().map(|&p| transform(p));
        let first = points.next().unwrap();
        builder.begin(point(first.x, first.y));
        for p in points {
            builder.line_to(point(p.x, p.y));
        }
        builder.end(true);
    }
    let path_data = builder.build();
    let options = FillOptions::default().with_fill_rule(match path.fill_rule {
        VectorFillRule::NonZero => FillRule::NonZero,
        VectorFillRule::EvenOdd => FillRule::EvenOdd,
    });
    let mut geometry: VertexBuffers<Pos2, u32> = VertexBuffers::new();
    let mut output = BuffersBuilder::new(&mut geometry, |vertex: FillVertex| {
        let p = vertex.position();
        pos2(p.x, p.y)
    });
    if FillTessellator::new()
        .tessellate_path(&path_data, &options, &mut output)
        .is_err()
    {
        log::warn!("Failed to tessellate a graphic preview");
        return Vec::new();
    }
    geometry
        .indices
        .chunks_exact(3)
        .map(|indices| {
            [
                geometry.vertices[indices[0] as usize],
                geometry.vertices[indices[1] as usize],
                geometry.vertices[indices[2] as usize],
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::ui::panels::feature_tools::preview::graphic::{dashed_segments, tessellate_fill};
    use eframe::egui::pos2;
    use felrax_core::milgraphics::VectorMilGraphic;

    #[test]
    fn preview_dashes_continue_across_vertices_and_closure() {
        let points = [pos2(0., 0.), pos2(3., 0.), pos2(3., 4.)];
        let segments = dashed_segments(&points, true, &[4., 2.], 1.);
        assert_eq!(segments[0], [pos2(0., 0.), pos2(3., 0.)]);
        assert_eq!(segments[1], [pos2(3., 0.), pos2(3., 1.)]);
        assert_eq!(segments[2], [pos2(3., 3.), pos2(3., 4.)]);
        assert_eq!(segments[3][0], pos2(3., 4.));
        assert!(dashed_segments(&points, false, &[0., 1.], 1.).is_empty());
    }

    #[test]
    fn preview_tessellation_preserves_holes() {
        let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <path d="M0 0 H10 V10 H0 Z M3 3 H7 V7 H3 Z" fill-rule="evenodd"/>
        </svg>"#;
        let graphic = VectorMilGraphic::from_svg(source, 1.0, 16.0).unwrap();
        let triangles = tessellate_fill(&graphic.paths[0], |(x, y)| pos2(x as f32, y as f32));
        let area: f32 = triangles
            .iter()
            .map(|[a, b, c]| ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() / 2.0)
            .sum();
        assert!((area - 84.0).abs() < 0.01, "triangle area {area}");
    }
}
