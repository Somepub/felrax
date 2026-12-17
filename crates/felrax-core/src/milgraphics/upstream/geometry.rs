use super::GraphicKind;
use super::{Cp, POINT_TEMPLATE_RADIUS, TemplateScene, VectorRgba};

pub(super) fn clean_points(points: &[Cp]) -> Vec<(f64, f64)> {
    let mut result = Vec::with_capacity(points.len());
    for point in points {
        let candidate = (point.x, point.y);
        if result.last().copied() != Some(candidate) {
            result.push(candidate);
        }
    }
    result
}

pub(super) fn trim_line_end(points: &[(f64, f64)], distance_to_trim: f64) -> Vec<(f64, f64)> {
    let total = polyline_length(points);
    let mut remaining = distance_to_trim.min(total * 0.5);
    let mut result = points.to_vec();
    while result.len() >= 2 && remaining > f64::EPSILON {
        let last = result[result.len() - 1];
        let previous = result[result.len() - 2];
        let segment = distance(previous, last);
        if segment <= remaining && result.len() > 2 {
            result.pop();
            remaining -= segment;
            continue;
        }
        if segment > f64::EPSILON {
            let keep = (segment - remaining).max(0.0) / segment;
            let new_last = (
                previous.0 + (last.0 - previous.0) * keep,
                previous.1 + (last.1 - previous.1) * keep,
            );
            if let Some(last) = result.last_mut() {
                *last = new_last;
            }
        }
        break;
    }
    result
}

pub(super) fn offset_polyline(points: &[(f64, f64)], offset: f64) -> Option<Vec<(f64, f64)>> {
    if points.len() < 2 {
        return None;
    }
    let segments = points
        .windows(2)
        .map(|pair| {
            let dx = pair[1].0 - pair[0].0;
            let dy = pair[1].1 - pair[0].1;
            let length = dx.hypot(dy);
            (length > f64::EPSILON).then_some((dx / length, dy / length))
        })
        .collect::<Option<Vec<_>>>()?;

    let mut result = Vec::with_capacity(points.len());
    for (index, &point) in points.iter().enumerate() {
        let normal = if index == 0 {
            let direction = segments[0];
            (-direction.1, direction.0)
        } else if index == points.len() - 1 {
            let direction = segments[segments.len() - 1];
            (-direction.1, direction.0)
        } else {
            let before = segments[index - 1];
            let after = segments[index];
            let before_normal = (-before.1, before.0);
            let after_normal = (-after.1, after.0);
            let sum = (
                before_normal.0 + after_normal.0,
                before_normal.1 + after_normal.1,
            );
            let sum_length = sum.0.hypot(sum.1);
            if sum_length <= f64::EPSILON {
                after_normal
            } else {
                let miter = (sum.0 / sum_length, sum.1 / sum_length);
                let denominator = (miter.0 * after_normal.0 + miter.1 * after_normal.1).abs();
                let scale = denominator.max(0.25).recip();
                (miter.0 * scale, miter.1 * scale)
            }
        };
        result.push((point.0 + normal.0 * offset, point.1 + normal.1 * offset));
    }
    Some(result)
}

pub(super) fn perpendicular_point(
    last: (f64, f64),
    second_last: (f64, f64),
    offset: f64,
) -> Option<(f64, f64)> {
    let dx = last.0 - second_last.0;
    let dy = last.1 - second_last.1;
    let length = dx.hypot(dy);
    (length > f64::EPSILON)
        .then_some((last.0 - dy / length * offset, last.1 + dx / length * offset))
}

pub(super) fn extend_point(
    last: (f64, f64),
    second_last: (f64, f64),
    distance: f64,
) -> Option<(f64, f64)> {
    let dx = last.0 - second_last.0;
    let dy = last.1 - second_last.1;
    let length = dx.hypot(dy);
    (length > f64::EPSILON).then_some((
        last.0 + dx / length * distance,
        last.1 + dy / length * distance,
    ))
}

pub(super) fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

pub(super) fn midpoint(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)
}

pub(super) enum Mapper {
    Line {
        template: Vec<(f64, f64)>,
        target: Vec<(f64, f64)>,
        scale: f64,
    },
    Point {
        source: (f64, f64),
        target: (f64, f64),
        scale: f64,
        angle: f64,
    },
    Polygon {
        template: Vec<(f64, f64)>,
        target: Vec<(f64, f64)>,
        source_center: (f64, f64),
        target_center: (f64, f64),
        rotation: f64,
    },
}

impl Mapper {
    pub(super) fn new(scene: &TemplateScene, points: &[Cp]) -> Option<Self> {
        if points.is_empty() {
            return None;
        }
        let base = &scene.base;
        let target = points
            .iter()
            .map(|point| (point.x, point.y))
            .collect::<Vec<_>>();
        if scene.kind() == GraphicKind::Point && base.contours.is_empty() {
            let scale = points
                .get(1)
                .map(|point| points[0].dist(point) / POINT_TEMPLATE_RADIUS)
                .unwrap_or(1.0);
            let angle = points
                .get(1)
                .map(|point| points[0].angle_to(point))
                .unwrap_or(0.0);
            return Some(Self::Point {
                source: (0.0, 0.0),
                target: target[0],
                scale,
                angle,
            });
        }
        match base.geometry_type.as_str() {
            "Point" => {
                let source = base.point.unwrap_or([0.0, 0.0]);
                let scale = points
                    .get(1)
                    .map(|point| points[0].dist(point) / POINT_TEMPLATE_RADIUS)
                    .unwrap_or(1.0);
                let angle = points
                    .get(1)
                    .map(|point| points[0].angle_to(point))
                    .unwrap_or(0.0);
                Some(Self::Point {
                    source: source.into(),
                    target: target[0],
                    scale,
                    angle,
                })
            }
            "Polygon" => {
                let template = base
                    .contours
                    .first()?
                    .points
                    .iter()
                    .map(|point| (*point).into())
                    .collect::<Vec<_>>();
                if template.len() < 3 || target.len() < 3 {
                    return None;
                }
                let source_center = centroid_pairs(&template);
                let target_center = centroid_pairs(&target);
                let source_angle = angle(source_center, template[0]);
                let target_angle = angle(target_center, target[0]);
                Some(Self::Polygon {
                    template,
                    target,
                    source_center,
                    target_center,
                    rotation: target_angle - source_angle,
                })
            }
            _ => {
                let template = base
                    .contours
                    .first()?
                    .points
                    .iter()
                    .map(|point| (*point).into())
                    .collect::<Vec<_>>();
                if template.len() < 2 || target.len() < 2 {
                    return None;
                }
                let template_length = polyline_length(&template);
                let target_length = polyline_length(&target);
                Some(Self::Line {
                    template,
                    target,
                    scale: target_length / template_length.max(f64::EPSILON),
                })
            }
        }
    }

    pub(super) fn map(&self, point: [f64; 2]) -> (f64, f64) {
        match self {
            Self::Line {
                template,
                target,
                scale,
            } => {
                let (station, lateral) = project_to_polyline(template, point.into());
                let fraction = station / polyline_length(template).max(f64::EPSILON);
                let (position, direction) =
                    sample_polyline(target, fraction * polyline_length(target));
                (
                    position.0 - direction.1 * lateral * scale,
                    position.1 + direction.0 * lateral * scale,
                )
            }
            Self::Point {
                source,
                target,
                scale,
                angle,
            } => {
                let x = (point[0] - source.0) * scale;
                let y = (point[1] - source.1) * scale;
                let (sin, cos) = angle.sin_cos();
                (target.0 + x * cos - y * sin, target.1 + x * sin + y * cos)
            }
            Self::Polygon {
                template,
                target,
                source_center,
                target_center,
                rotation,
            } => {
                let vector = (point[0] - source_center.0, point[1] - source_center.1);
                let source_angle = vector.1.atan2(vector.0);
                let source_radius =
                    ray_radius(template, *source_center, source_angle).max(f64::EPSILON);
                let normalized_radius = vector.0.hypot(vector.1) / source_radius;
                let target_angle = source_angle + rotation;
                let target_radius = ray_radius(target, *target_center, target_angle);
                (
                    target_center.0 + target_angle.cos() * target_radius * normalized_radius,
                    target_center.1 + target_angle.sin() * target_radius * normalized_radius,
                )
            }
        }
    }
}

pub(super) fn parse_color(value: &str) -> Option<VectorRgba> {
    let value = value.trim().strip_prefix('#')?;
    let (r, g, b, a) = match value.len() {
        6 => (
            u8::from_str_radix(&value[0..2], 16).ok()?,
            u8::from_str_radix(&value[2..4], 16).ok()?,
            u8::from_str_radix(&value[4..6], 16).ok()?,
            255,
        ),
        8 => (
            u8::from_str_radix(&value[0..2], 16).ok()?,
            u8::from_str_radix(&value[2..4], 16).ok()?,
            u8::from_str_radix(&value[4..6], 16).ok()?,
            u8::from_str_radix(&value[6..8], 16).ok()?,
        ),
        _ => return None,
    };
    Some(VectorRgba { r, g, b, a })
}

pub(super) fn centroid(points: &[Cp]) -> (f64, f64) {
    centroid_pairs(
        &points
            .iter()
            .map(|point| (point.x, point.y))
            .collect::<Vec<_>>(),
    )
}

pub(super) fn centroid_pairs(points: &[(f64, f64)]) -> (f64, f64) {
    let count = points.len().max(1) as f64;
    (
        points.iter().map(|point| point.0).sum::<f64>() / count,
        points.iter().map(|point| point.1).sum::<f64>() / count,
    )
}

pub(super) fn angle(from: (f64, f64), to: (f64, f64)) -> f64 {
    (to.1 - from.1).atan2(to.0 - from.0)
}

pub(super) fn polyline_length(points: &[(f64, f64)]) -> f64 {
    points
        .windows(2)
        .map(|pair| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1))
        .sum()
}

pub(super) fn project_to_polyline(points: &[(f64, f64)], point: (f64, f64)) -> (f64, f64) {
    let mut best = (0.0, 0.0, f64::INFINITY);
    let mut accumulated = 0.0;
    for pair in points.windows(2) {
        let dx = pair[1].0 - pair[0].0;
        let dy = pair[1].1 - pair[0].1;
        let length = dx.hypot(dy);
        if length <= f64::EPSILON {
            continue;
        }
        let t = (((point.0 - pair[0].0) * dx + (point.1 - pair[0].1) * dy) / length.powi(2))
            .clamp(0.0, 1.0);
        let projected = (pair[0].0 + dx * t, pair[0].1 + dy * t);
        let offset = (point.0 - projected.0, point.1 - projected.1);
        let distance = offset.0.hypot(offset.1);
        if distance < best.2 {
            let signed = (dx * offset.1 - dy * offset.0).signum() * distance;
            best = (accumulated + length * t, signed, distance);
        }
        accumulated += length;
    }
    (best.0, best.1)
}

pub(super) fn sample_polyline(points: &[(f64, f64)], distance: f64) -> ((f64, f64), (f64, f64)) {
    let mut remaining = distance.clamp(0.0, polyline_length(points));
    for pair in points.windows(2) {
        let dx = pair[1].0 - pair[0].0;
        let dy = pair[1].1 - pair[0].1;
        let length = dx.hypot(dy);
        if length <= f64::EPSILON {
            continue;
        }
        if remaining <= length {
            let t = remaining / length;
            return (
                (pair[0].0 + dx * t, pair[0].1 + dy * t),
                (dx / length, dy / length),
            );
        }
        remaining -= length;
    }
    let last = points[points.len() - 1];
    let before = points[points.len() - 2];
    let dx = last.0 - before.0;
    let dy = last.1 - before.1;
    let length = dx.hypot(dy).max(f64::EPSILON);
    (last, (dx / length, dy / length))
}

pub(super) fn ray_radius(points: &[(f64, f64)], center: (f64, f64), ray_angle: f64) -> f64 {
    let direction = (ray_angle.cos(), ray_angle.sin());
    let mut best: f64 = 0.0;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        let edge = (b.0 - a.0, b.1 - a.1);
        let offset = (a.0 - center.0, a.1 - center.1);
        let cross = direction.0 * edge.1 - direction.1 * edge.0;
        if cross.abs() <= f64::EPSILON {
            continue;
        }
        let ray_t = (offset.0 * edge.1 - offset.1 * edge.0) / cross;
        let edge_t = (offset.0 * direction.1 - offset.1 * direction.0) / cross;
        if ray_t >= 0.0 && (0.0..=1.0).contains(&edge_t) {
            best = best.max(ray_t);
        }
    }
    best
}
