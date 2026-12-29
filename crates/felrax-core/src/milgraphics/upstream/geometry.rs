use crate::milgraphics::upstream::{POINT_TEMPLATE_RADIUS, TemplateScene};
use crate::milgraphics::{Cp, GraphicKind, VectorRgba};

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
    Affine {
        source: [(f64, f64); 3],
        target: [(f64, f64); 3],
        scale: f64,
        angle: f64,
    },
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
    pub(super) fn world_scale(&self) -> f64 {
        match self {
            Self::Point { scale, .. } | Self::Line { scale, .. } | Self::Affine { scale, .. } => {
                *scale
            }
            Self::Polygon {
                template, target, ..
            } => {
                let perimeter = |points: &[(f64, f64)]| {
                    polyline_length(points) + distance(points[0], points[points.len() - 1])
                };
                perimeter(target) / perimeter(template).max(f64::EPSILON)
            }
        }
    }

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
        // A translated, rotated or uniformly scaled copy can be mapped exactly.
        // Avoid projecting its marks onto edges, especially near corners.
        if let Some(contour) = base.contours.first() {
            let mut source: Vec<(f64, f64)> = contour.points.iter().map(|p| (*p).into()).collect();
            let mut destination = target.clone();
            if source.len() > 1 && source.first() == source.last() {
                source.pop();
            }
            if destination.len() > 1 && destination.first() == destination.last() {
                destination.pop();
            }
            if let Some((origin, destination_origin, scale, angle)) =
                similarity_transform(&source, &destination)
            {
                return Some(Self::Point {
                    source: origin,
                    target: destination_origin,
                    scale,
                    angle,
                });
            }
            if base.geometry_type == "LineString"
                && let (Ok(source), Ok(target)) = (
                    <[(f64, f64); 3]>::try_from(source.as_slice()),
                    <[(f64, f64); 3]>::try_from(destination.as_slice()),
                )
                && let Some(mapper) = affine_mapper(source, target)
            {
                return Some(mapper);
            }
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
                let mut template = base
                    .contours
                    .first()?
                    .points
                    .iter()
                    .map(|point| (*point).into())
                    .collect::<Vec<_>>();
                let mut target = target;
                if template.len() > 1 && template.first() == template.last() {
                    template.pop();
                }
                if target.len() > 1 && target.first() == target.last() {
                    target.pop();
                }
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
            Self::Affine { source, target, .. } => {
                let a = (source[1].0 - source[0].0, source[1].1 - source[0].1);
                let b = (source[2].0 - source[0].0, source[2].1 - source[0].1);
                let p = (point[0] - source[0].0, point[1] - source[0].1);
                let determinant = a.0 * b.1 - a.1 * b.0;
                let u = (p.0 * b.1 - p.1 * b.0) / determinant;
                let v = (a.0 * p.1 - a.1 * p.0) / determinant;
                (
                    target[0].0 + u * (target[1].0 - target[0].0) + v * (target[2].0 - target[0].0),
                    target[0].1 + u * (target[1].1 - target[0].1) + v * (target[2].1 - target[0].1),
                )
            }
            Self::Line {
                template,
                target,
                scale,
            } => {
                if let Some((
                    source,
                    destination,
                    source_direction,
                    target_direction,
                    local_scale,
                )) = corresponding_segment(template, target, point.into())
                {
                    let offset = (point[0] - source.0, point[1] - source.1);
                    let along = offset.0 * source_direction.0 + offset.1 * source_direction.1;
                    let lateral = source_direction.0 * offset.1 - source_direction.1 * offset.0;
                    return (
                        destination.0
                            + (target_direction.0 * along - target_direction.1 * lateral)
                                * local_scale,
                        destination.1
                            + (target_direction.1 * along + target_direction.0 * lateral)
                                * local_scale,
                    );
                }
                let (station, along, lateral) = project_to_polyline(template, point.into());
                let fraction = station / polyline_length(template).max(f64::EPSILON);
                let (position, direction) =
                    sample_polyline(target, fraction * polyline_length(target));
                (
                    position.0 + (direction.0 * along - direction.1 * lateral) * scale,
                    position.1 + (direction.1 * along + direction.0 * lateral) * scale,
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

    /// Preserve the fixed part of a mark when a two-point input changes length.
    pub(super) fn map_fixed(&self, point: [f64; 2], fixed: Option<[f64; 2]>) -> (f64, f64) {
        let mapped = self.map(point);
        if let (Self::Point { scale, angle, .. }, Some(fixed)) = (self, fixed) {
            let (sin, cos) = angle.sin_cos();
            return (
                mapped.0 + (1.0 - scale) * (fixed[0] * cos - fixed[1] * sin),
                mapped.1 + (1.0 - scale) * (fixed[0] * sin + fixed[1] * cos),
            );
        }
        mapped
    }

    /// Keep a sampled mark's screen offset fixed as the map resolution changes.
    pub(super) fn map_screen(
        &self,
        point: [f64; 2],
        offset: [f64; 2],
        sample_resolution: f64,
        sample_scale: f64,
        resolution: f64,
        fixed: Option<[f64; 2]>,
    ) -> (f64, f64) {
        let base = [
            point[0] - offset[0] * sample_resolution * sample_scale,
            point[1] - offset[1] * sample_resolution * sample_scale,
        ];
        let position = self.map_fixed(base, fixed);
        let rotation = self.rotation_at(base);
        let (sin, cos) = rotation.sin_cos();
        (
            position.0 + (offset[0] * cos - offset[1] * sin) * resolution,
            position.1 + (offset[0] * sin + offset[1] * cos) * resolution,
        )
    }

    pub(super) fn rotation_at(&self, point: [f64; 2]) -> f64 {
        match self {
            Self::Affine { angle, .. } => *angle,
            Self::Point { angle, .. } => *angle,
            Self::Polygon { rotation, .. } => *rotation,
            Self::Line {
                template, target, ..
            } => {
                if let Some((_, _, source, target, _)) =
                    corresponding_segment(template, target, point.into())
                {
                    return target.1.atan2(target.0) - source.1.atan2(source.0);
                }
                let (station, _, _) = project_to_polyline(template, point.into());
                let fraction = station / polyline_length(template).max(f64::EPSILON);
                let (_, source_direction) = sample_polyline(template, station);
                let (_, target_direction) =
                    sample_polyline(target, fraction * polyline_length(target));
                target_direction.1.atan2(target_direction.0)
                    - source_direction.1.atan2(source_direction.0)
            }
        }
    }
}

fn affine_mapper(source: [(f64, f64); 3], target: [(f64, f64); 3]) -> Option<Mapper> {
    let a = (source[1].0 - source[0].0, source[1].1 - source[0].1);
    let b = (source[2].0 - source[0].0, source[2].1 - source[0].1);
    let determinant = a.0 * b.1 - a.1 * b.0;
    let source_length = a.0.hypot(a.1);
    if source_length <= f64::EPSILON || determinant.abs() < source_length.powi(2) * 1e-4 {
        return None;
    }
    let target_axis = (target[1].0 - target[0].0, target[1].1 - target[0].1);
    let scale = target_axis.0.hypot(target_axis.1) / source_length;
    if !scale.is_finite() || scale <= f64::EPSILON {
        return None;
    }
    let angle = target_axis.1.atan2(target_axis.0) - a.1.atan2(a.0);
    Some(Mapper::Affine {
        source,
        target,
        scale,
        angle,
    })
}

type SegmentMapping = ((f64, f64), (f64, f64), (f64, f64), (f64, f64), f64);

/// Match corresponding segments so moving an interior control point preserves
/// its position even when adjacent segment lengths change.
fn corresponding_segment(
    source: &[(f64, f64)],
    target: &[(f64, f64)],
    point: (f64, f64),
) -> Option<SegmentMapping> {
    if source.len() != target.len() || source.len() < 3 {
        return None;
    }
    let mut best = None;
    let mut best_distance = f64::INFINITY;
    for (a, b) in source.windows(2).zip(target.windows(2)) {
        let source_delta = (a[1].0 - a[0].0, a[1].1 - a[0].1);
        let target_delta = (b[1].0 - b[0].0, b[1].1 - b[0].1);
        let source_length = source_delta.0.hypot(source_delta.1);
        let target_length = target_delta.0.hypot(target_delta.1);
        if source_length <= f64::EPSILON || target_length <= f64::EPSILON {
            continue;
        }
        let t = (((point.0 - a[0].0) * source_delta.0 + (point.1 - a[0].1) * source_delta.1)
            / source_length.powi(2))
        .clamp(0.0, 1.0);
        let source_point = (a[0].0 + t * source_delta.0, a[0].1 + t * source_delta.1);
        let distance = distance(point, source_point);
        if distance < best_distance {
            best_distance = distance;
            best = Some((
                source_point,
                (b[0].0 + t * target_delta.0, b[0].1 + t * target_delta.1),
                (
                    source_delta.0 / source_length,
                    source_delta.1 / source_length,
                ),
                (
                    target_delta.0 / target_length,
                    target_delta.1 / target_length,
                ),
                target_length / source_length,
            ));
        }
    }
    best
}

fn similarity_transform(
    source: &[(f64, f64)],
    target: &[(f64, f64)],
) -> Option<((f64, f64), (f64, f64), f64, f64)> {
    if source.len() < 2 || source.len() != target.len() {
        return None;
    }
    let a = source[0];
    let b = target[0];
    let index = (1..source.len()).find(|&index| distance(a, source[index]) > f64::EPSILON)?;
    let source_vector = (source[index].0 - a.0, source[index].1 - a.1);
    let target_vector = (target[index].0 - b.0, target[index].1 - b.1);
    let scale = target_vector.0.hypot(target_vector.1) / source_vector.0.hypot(source_vector.1);
    if !scale.is_finite() || scale <= f64::EPSILON {
        return None;
    }
    let rotation = target_vector.1.atan2(target_vector.0) - source_vector.1.atan2(source_vector.0);
    let (sin, cos) = rotation.sin_cos();
    let tolerance = (distance(b, target[index]) * 1e-8).max(1e-7);
    for (&from, &to) in source.iter().zip(target) {
        let x = (from.0 - a.0) * scale;
        let y = (from.1 - a.1) * scale;
        let mapped = (b.0 + x * cos - y * sin, b.1 + x * sin + y * cos);
        if distance(mapped, to) > tolerance {
            return None;
        }
    }
    Some((a, b, scale, rotation))
}

pub(super) fn parse_color(value: &str) -> Option<VectorRgba> {
    let value = value.trim();
    let named = match value.to_ascii_lowercase().as_str() {
        "black" => Some("#000000"),
        "white" => Some("#ffffff"),
        _ => None,
    };
    let value = named.unwrap_or(value);
    if let Some(channels) = value
        .strip_prefix("rgba(")
        .or_else(|| value.strip_prefix("rgb("))
        .and_then(|value| value.strip_suffix(')'))
    {
        let parts: Vec<_> = channels.split(',').map(str::trim).collect();
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let channel = |index: usize| parts[index].parse::<u8>().ok();
        let alpha = if parts.len() == 4 {
            let alpha = parts[3].parse::<f64>().ok()?;
            if !alpha.is_finite() {
                return None;
            }
            (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            255
        };
        return Some(VectorRgba {
            r: channel(0)?,
            g: channel(1)?,
            b: channel(2)?,
            a: alpha,
        });
    }
    let value = value.strip_prefix('#')?;
    if !value.is_ascii() {
        return None;
    }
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

#[cfg(test)]
mod tests {
    use crate::milgraphics::VectorRgba;
    use crate::milgraphics::upstream::geometry::{
        Mapper, parse_color, project_to_polyline, similarity_transform,
    };

    #[test]
    fn projection_keeps_both_residual_components_at_endpoints() {
        let (station, along, lateral) = project_to_polyline(&[(0., 0.), (10., 0.)], (13., 4.));
        assert_eq!((station, along, lateral), (10., 3., 4.));
        let (station, along, lateral) = project_to_polyline(&[(0., 0.), (10., 0.)], (-3., -4.));
        assert_eq!((station, along, lateral), (0., -3., -4.));
    }

    #[test]
    fn similarity_accepts_rotation_and_scale_but_rejects_deformation() {
        let source = [(0., 0.), (10., 0.), (10., 5.)];
        let target = [(3., 4.), (3., 24.), (-7., 24.)];
        let (_, _, scale, angle) = similarity_transform(&source, &target).unwrap();
        assert!((scale - 2.).abs() < 1e-8);
        assert!((angle - std::f64::consts::FRAC_PI_2).abs() < 1e-8);
        assert!(similarity_transform(&source, &[(3., 4.), (3., 24.), (-6., 24.)]).is_none());
    }

    #[test]
    fn reference_colors_keep_alpha() {
        assert_eq!(
            parse_color("rgba(85, 119, 136, 0.25)"),
            Some(VectorRgba {
                r: 85,
                g: 119,
                b: 136,
                a: 64
            })
        );
        assert_eq!(parse_color("white").unwrap().a, 255);
        assert!(parse_color("rgba(1,2,3,NaN)").is_none());
        assert!(parse_color("#ééé").is_none());
    }

    #[test]
    fn screen_offsets_remain_pixel_sized_after_zoom_and_rotation() {
        let mapper = Mapper::Point {
            source: (0., 0.),
            target: (10., 20.),
            scale: 3.,
            angle: std::f64::consts::FRAC_PI_2,
        };
        // The sample point is a 2px offset from its world anchor at resolution 5.
        let result = mapper.map_screen([4., 10.], [0., 2.], 5., 1., 8.);
        assert!((result.0 - (-6.)).abs() < 1e-8);
        assert!((result.1 - 32.).abs() < 1e-8);
    }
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

pub(super) fn project_to_polyline(points: &[(f64, f64)], point: (f64, f64)) -> (f64, f64, f64) {
    let mut best = (0.0, 0.0, 0.0, f64::INFINITY);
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
        if distance < best.3 {
            // At a vertex the nearest point can have a tangential residual.
            // Retaining both components preserves decorations beyond endpoints.
            let along = (dx * offset.0 + dy * offset.1) / length;
            let lateral = (dx * offset.1 - dy * offset.0) / length;
            best = (accumulated + length * t, along, lateral, distance);
        }
        accumulated += length;
    }
    (best.0, best.1, best.2)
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
