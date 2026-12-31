use crate::milgraphics::reference::core::geometry::{
    compute_arrowhead_points, get_disrupt_graphic,
};
use crate::milgraphics::reference::core::js::sign;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::{line_of, line_with};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};
use std::f64::consts::PI;

const MIDDLE_REACH: f64 = 0.754;
const MIDDLE_TAIL: f64 = 0.621;
const SHORT_REACH: f64 = 0.523;
const ARROWHEAD_REACH: f64 = 0.167;

fn prongs(coords: &[P]) -> Option<Vec<Line>> {
    let &[first, second, tip, ..] = coords else {
        return None;
    };
    let bar = turf::bearing(first, second);
    let middle = turf::midpoint(first, second);
    let to_tip = turf::bearing(second, tip);
    let span = turf::distance(second, tip);
    let across = span * (((to_tip - bar) * PI) / 180.0).sin();
    let reach = across.abs();
    if !reach.is_finite() || reach <= 0.0 {
        return None;
    }
    let out = bar + sign(across) * 90.0;
    let along = |from: P, meters: f64| {
        let bearing = if meters > 0.0 { out } else { out + 180.0 };
        turf::destination(from, meters.abs(), bearing)
    };
    let arrow = |from: P, to: P| {
        [
            vec![from, to],
            compute_arrowhead_points(from, to, reach * ARROWHEAD_REACH, 45.0),
        ]
    };
    let mut lines = arrow(second, along(second, reach)).to_vec();
    lines.extend(arrow(first, along(first, reach * SHORT_REACH)));
    lines.extend(arrow(
        along(middle, -reach * MIDDLE_TAIL),
        along(middle, reach * MIDDLE_REACH),
    ));
    lines.push(vec![first, second]);
    Some(lines)
}

pub fn graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let coords = line_of(base)?;
    prongs(coords)
        .map_or_else(
            || get_disrupt_graphic(coords, opts.size.unwrap_or(f64::NAN)),
            Ok,
        )
        .map(Geom::MultiLineString)
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_with(base, 1).map(|line| Geom::MultiPoint(vec![line[0]]))
}
