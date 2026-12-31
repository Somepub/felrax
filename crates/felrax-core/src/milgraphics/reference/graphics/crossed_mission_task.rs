use crate::milgraphics::reference::core::anchors::{to_degrees, to_radians};
use crate::milgraphics::reference::core::geometry::{
    compute_arrowhead_points, translate_coordinates,
};
use crate::milgraphics::reference::core::js::hypot;
use crate::milgraphics::reference::graphics::base::point_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options};
use std::f64::consts::PI;

const WIDE_ASPECT: f64 = 2.0 / 3.0;
const ARROWHEAD_RATIO: f64 = 0.22;
const ARROWHEAD_DEG: f64 = 30.0;

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let center = point_of(base)?;
    let size = opts.size.ok_or(CannotDraw)?;
    let headed = name == Name::Interdict;
    let slant = to_degrees(WIDE_ASPECT.atan());
    let reach = hypot(1.0, WIDE_ASPECT);
    let arms = if headed {
        [(0.0, 1.0), (slant, reach)]
    } else {
        [(slant, reach), (180.0 - slant, reach)]
    };
    let mut lines: Vec<Line> = arms
        .iter()
        .map(|(degrees, reach)| {
            let half = size * reach;
            let angle = to_radians(degrees + opts.rotation);
            vec![
                translate_coordinates(center, half, angle + PI),
                translate_coordinates(center, half, angle),
            ]
        })
        .collect();
    if headed {
        let heads: Vec<Line> = lines
            .iter()
            .map(|arm| {
                compute_arrowhead_points(arm[0], arm[1], size * ARROWHEAD_RATIO, ARROWHEAD_DEG)
            })
            .collect();
        lines.extend(heads);
    }
    Ok(Geom::MultiLineString(lines))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    point_of(base).map(Geom::Point)
}
