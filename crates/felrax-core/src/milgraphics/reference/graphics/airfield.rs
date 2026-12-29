use crate::milgraphics::reference::core::anchors::to_radians;
use crate::milgraphics::reference::core::geometry::translate_coordinates;
use crate::milgraphics::reference::graphics::base::point_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Options};
use std::f64::consts::PI;

const ARMS: [(f64, f64); 2] = [(0.0, 1.0), (32.0, 1.05)];

pub fn graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let center = point_of(base)?;
    let size = opts.size.ok_or(CannotDraw)?;
    let arm = |(degrees, reach): (f64, f64)| {
        let angle = to_radians(degrees + opts.rotation);
        let half = size * reach;
        vec![
            translate_coordinates(center, half, angle + PI),
            translate_coordinates(center, half, angle),
        ]
    };
    Ok(Geom::MultiLineString(ARMS.map(arm).to_vec()))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    point_of(base).map(Geom::Point)
}
