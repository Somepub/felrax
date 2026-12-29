use crate::milgraphics::reference::core::geometry::compute_parallel_line_string;
use crate::milgraphics::reference::core::js::sign;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_with;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Options, P};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SideOffset {
    pub across: f64,
    pub middle: P,
    pub axis: f64,
}

pub fn side_offset(coords: &[P]) -> Option<SideOffset> {
    let &[start, end, side, ..] = coords else {
        return None;
    };
    let span = turf::distance(start, end);
    if !span.is_finite() || span <= 0.0 {
        return None;
    }
    let axis = turf::bearing(start, end);
    let middle = turf::destination(start, span / 2.0, axis);
    let reach = turf::distance(middle, side);
    let across = reach * (((turf::bearing(middle, side) - axis) * PI) / 180.0).sin();
    (across.is_finite() && across != 0.0).then_some(SideOffset {
        across,
        middle,
        axis,
    })
}

pub fn half_width_from_side(coords: &[P], radius: Option<f64>) -> f64 {
    side_offset(coords).map_or_else(|| radius.unwrap_or(0.0).max(1.0), |side| side.across.abs())
}

pub fn side_point(coords: &[P], radius: Option<f64>, half: Option<f64>) -> P {
    if let Some(side) = side_offset(coords) {
        return turf::destination(
            side.middle,
            half.unwrap_or(side.across.abs()),
            side.axis + sign(side.across) * 90.0,
        );
    }
    let span = turf::distance(coords[0], coords[1]);
    let axis = turf::bearing(coords[0], coords[1]);
    let middle = turf::destination(coords[0], span / 2.0, axis);
    turf::destination(middle, half_width_from_side(coords, radius), axis + 90.0)
}

pub fn explosives_readiness_graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let coords = line_with(base, 2)?;
    let half = half_width_from_side(coords, opts.radius);
    let right = compute_parallel_line_string(&coords[..2], half)?;
    let left = compute_parallel_line_string(&coords[..2], -half)?;
    let rails = if side_offset(coords).is_none_or(|side| side.across > 0.0) {
        vec![right, left]
    } else {
        vec![left, right]
    };
    Ok(Geom::MultiLineString(rails))
}

pub fn bar_symbol_dashes(name: Name) -> Option<[bool; 2]> {
    match name {
        Name::ExplosivesPlannedStateOfReadiness => Some([true, true]),
        Name::ExplosivesStateOfReadiness1Safe => Some([true, false]),
        Name::ExplosivesStateOfReadiness2ArmedButPassable => Some([false, false]),
        _ => None,
    }
}
