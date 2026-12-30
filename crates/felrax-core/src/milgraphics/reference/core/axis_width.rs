use crate::milgraphics::reference::core::families::{
    carries_width_point_in_base, draws_tip_first, is_field_of_fire,
};
use crate::milgraphics::reference::core::geometry::{
    compute_parallel_line_string, get_perpendicular_point, trim_line_end,
};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Line, P};
use std::f64::consts::PI;

pub const BY_FIRE_STANDOFF: f64 = 0.8;
pub const BY_FIRE_SHAFT: f64 = 1.05;

pub fn generator_order(name: Name, coords: &[P]) -> Line {
    let mut out = coords.to_vec();
    if !draws_tip_first(name) || coords.len() < 2 {
        return out;
    }
    if is_field_of_fire(name) || name == Name::SearchArea {
        out.swap(0, 1);
    } else {
        out.reverse();
    }
    out
}

pub fn tip_overhang_of(name: Name) -> f64 {
    match name {
        Name::MainAxisOfAdvanceFeint => 2.25,
        Name::CounterattackByFire => 1.5 + BY_FIRE_STANDOFF + BY_FIRE_SHAFT,
        Name::MobileDefense | Name::InfiltrationLane => 0.0,
        _ => 1.5,
    }
}

pub fn axis_of(name: Name, coords: &[P]) -> &[P] {
    if !carries_width_point_in_base(name) || coords.len() < 3 {
        coords
    } else {
        &coords[..coords.len() - 1]
    }
}

fn half_width_across(built: &[P], point: P) -> f64 {
    let tip = built[built.len() - 1];
    let next = built[built.len() - 2];
    let reach = turf::distance(tip, point);
    if reach == 0.0 {
        return 0.0;
    }
    let off_axis = ((turf::bearing(tip, point) - turf::bearing(tip, next) + 540.0) % 360.0) - 180.0;
    (reach * ((off_axis * PI) / 180.0).sin()).abs() / 2.0
}

pub fn half_width_from_base(name: Name, coords: &[P]) -> Option<f64> {
    if !carries_width_point_in_base(name) || coords.len() < 3 {
        return None;
    }
    let axis = axis_of(name, coords);
    Some(half_width_across(
        &generator_order(name, axis),
        coords[coords.len() - 1],
    ))
}

fn drawn_width_corner(built: &[P], spend: f64, overhang: f64) -> Option<P> {
    let centerline = trim_line_end(built, spend * overhang).ok()?;
    if centerline.len() < 2 {
        return None;
    }
    let head = compute_parallel_line_string(&centerline, -spend).ok()?;
    Some(get_perpendicular_point(
        head[head.len() - 1],
        head[head.len() - 2],
        -spend,
    ))
}

fn width_point_for_built_axis(built: &[P], half_width: f64, overhang: f64) -> Option<P> {
    if built.len() < 2 || half_width.is_nan() || half_width <= 0.0 {
        return None;
    }
    let mut spend = half_width;
    let mut point = drawn_width_corner(built, spend, overhang)?;
    for _ in 0..6 {
        let read = half_width_across(built, point);
        if read.is_nan() || read <= 0.0 || (read - half_width).abs() / half_width < 1e-9 {
            break;
        }
        spend *= half_width / read;
        point = drawn_width_corner(built, spend, overhang)?;
    }
    Some(point)
}

pub fn square_width_point(name: Name, coords: &[P]) -> Line {
    match half_width_from_base(name, coords).filter(|&half| half > 0.0) {
        Some(half_width) => with_width_point(name, axis_of(name, coords), half_width),
        None => coords.to_vec(),
    }
}

pub fn ends_with_width_point(name: Name, coords: &[P]) -> bool {
    let squared = square_width_point(name, coords);
    let (Some(&tip), Some(&last), Some(&settled)) = (coords.first(), coords.last(), squared.last())
    else {
        return false;
    };
    carries_width_point_in_base(name)
        && coords.len() >= 3
        && turf::distance(last, settled) <= (turf::distance(tip, last) * 1e-6).max(0.01)
}

pub fn with_width_point(name: Name, axis: &[P], half_width: f64) -> Line {
    let mut out = axis.to_vec();
    if !carries_width_point_in_base(name) {
        return out;
    }
    out.extend(width_point_for_built_axis(
        &generator_order(name, axis),
        half_width,
        tip_overhang_of(name),
    ));
    out
}
