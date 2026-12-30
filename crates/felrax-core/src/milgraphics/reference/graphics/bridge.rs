use crate::milgraphics::reference::core::anchors::{parallel_rail_anchors, parallel_rail_frame};
use crate::milgraphics::reference::core::geometry::{
    compute_parallel_line_string, get_bridge_label_points, simple_line_to_crowbar,
};
use crate::milgraphics::reference::core::js::truthy_or;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};
use std::f64::consts::FRAC_1_SQRT_2;

const FLARE_REACH: f64 = FRAC_1_SQRT_2;

pub fn rails_of(coords: &[P], stored: usize, opts: &Options) -> (Line, f64) {
    let drawn = match parallel_rail_anchors(coords, stored, None) {
        Some(anchors) => parallel_rail_frame(&anchors),
        None => parallel_rail_frame(coords),
    };
    drawn.map_or_else(
        || (coords.to_vec(), truthy_or(opts.radius, 20.0)),
        |(centre, half)| (centre.to_vec(), half),
    )
}

fn rails(base: &Geom, opts: &Options) -> Drawn<(Line, f64)> {
    let coords = line_of(base)?;
    Ok(rails_of(
        coords,
        if coords.len() >= 4 { 4 } else { 3 },
        opts,
    ))
}

pub fn graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let (centre, half) = rails(base, opts)?;
    let left = compute_parallel_line_string(&centre, half)?;
    let right = compute_parallel_line_string(&centre, -half)?;
    Ok(Geom::MultiLineString(vec![
        simple_line_to_crowbar(&left, half, false)?,
        simple_line_to_crowbar(&right, half, true)?,
    ]))
}

pub fn labels(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let (centre, half) = rails(base, opts)?;
    get_bridge_label_points(&centre, (FLARE_REACH * half) / 1.5).map(Geom::MultiPoint)
}
