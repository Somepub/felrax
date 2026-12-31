use crate::milgraphics::reference::core::anchors::{polar, to_radians};
use crate::milgraphics::reference::graphics::base::point_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Options};
use std::f64::consts::SQRT_2;

const ARROW_ANGLES_DEG: [f64; 4] = [45.0, 135.0, 225.0, 315.0];
const REACH_TO_TIP: f64 = 0.192;
const REACH_TO_HEAD_LENGTH: f64 = 0.222;
const REACH_TO_HEAD_HALF_WIDTH: f64 = 0.12;
const REACH_TO_SHAFT_HALF_WIDTH: f64 = 0.048;

pub fn graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let center = point_of(base)?;
    let reach = opts.size.ok_or(CannotDraw)? * SQRT_2;
    let tip = reach * REACH_TO_TIP;
    let head_base = tip + reach * REACH_TO_HEAD_LENGTH;
    let head_half = reach * REACH_TO_HEAD_HALF_WIDTH;
    let shaft_half = reach * REACH_TO_SHAFT_HALF_WIDTH;
    let outline = [
        (reach, shaft_half),
        (reach, -shaft_half),
        (head_base, -shaft_half),
        (head_base, -head_half),
        (tip, 0.0),
        (head_base, head_half),
        (head_base, shaft_half),
        (reach, shaft_half),
    ];
    let arrow = |degrees: f64| {
        let axis = to_radians(degrees + opts.rotation);
        let ring = outline.map(|(along, across)| polar(center, axis, along, across));
        Geom::Polygon(vec![ring.to_vec()])
    };
    Ok(Geom::Collection(
        ARROW_ANGLES_DEG.into_iter().map(arrow).collect(),
    ))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    point_of(base).map(Geom::Point)
}
