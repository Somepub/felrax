use crate::milgraphics::reference::core::geometry::compute_parallel_line_string;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_with;
use crate::milgraphics::reference::graphics::explosives_readiness::{
    half_width_from_side, side_point,
};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};
use std::f64::consts::SQRT_2;

const MAX_HALF_WIDTH_RATIO: f64 = 0.25;
const MIN_HALF_WIDTH_RATIO: f64 = 0.025;
const LEGACY_HALF_WIDTH_RATIO: f64 = 0.1 / SQRT_2;

fn clamp_half_width(half: f64, length: f64) -> f64 {
    (length * MIN_HALF_WIDTH_RATIO)
        .max(half)
        .min(length * MAX_HALF_WIDTH_RATIO)
}

pub fn clamp_roadblock_base(points: &[P]) -> Line {
    if points.len() < 3 {
        return points.to_vec();
    }
    let length = turf::distance(points[0], points[1]);
    if length.is_nan() || length <= 0.0 {
        return points.to_vec();
    }
    let half = half_width_from_side(points, None);
    let clamped = clamp_half_width(half, length);
    if clamped == half {
        points.to_vec()
    } else {
        vec![
            points[0],
            points[1],
            side_point(points, None, Some(clamped)),
        ]
    }
}

pub fn roadblock_complete_graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let points = line_with(base, 2)?;
    let (start, end) = (points[0], points[1]);
    let length = turf::distance(start, end);
    if length.is_nan() || length <= 0.0 {
        return Ok(Geom::MultiLineString(Vec::new()));
    }
    let stated = if points.len() >= 3 {
        half_width_from_side(points, opts.radius)
    } else {
        opts.radius.unwrap_or(length * LEGACY_HALF_WIDTH_RATIO)
    };
    let half = clamp_half_width(stated, length);
    let axis = turf::bearing(start, end);
    let middle = turf::destination(start, length / 2.0, axis);
    let across = [
        turf::destination(middle, length / 2.0, axis - 90.0),
        turf::destination(middle, length / 2.0, axis + 90.0),
    ];
    Ok(Geom::MultiLineString(vec![
        compute_parallel_line_string(&[start, end], half)?,
        compute_parallel_line_string(&[start, end], -half)?,
        compute_parallel_line_string(&across, half)?,
        compute_parallel_line_string(&across, -half)?,
    ]))
}
