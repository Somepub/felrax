use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Options, P};
use std::f64::consts::PI;

pub fn graphics(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    let line = line_of(base)?;
    let &[tip1, tip2, rear, ..] = line else {
        return Ok(Geom::MultiLineString(vec![line.to_vec()]));
    };
    let opening = turf::midpoint(tip1, tip2);
    let across_opening = turf::bearing(tip2, tip1);
    let toward_opening = turf::bearing(rear, opening);
    let turn = |bearing: f64| angle_between(bearing, toward_opening).abs();
    let (left, right) = (across_opening - 90.0, across_opening + 90.0);
    let forward = if turn(right) < turn(left) {
        right
    } else {
        left
    };
    let skew = angle_between(toward_opening, forward);
    let length = (turf::distance(rear, opening) * ((skew * PI) / 180.0).cos()).abs();
    let back = |from: P| turf::destination(from, length, forward + 180.0);
    let (rear1, rear2) = (back(tip1), back(tip2));
    Ok(Geom::MultiLineString(vec![
        vec![rear1, tip1],
        vec![rear2, tip2],
        vec![rear1, rear2],
    ]))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_of(base).map(|line| Geom::MultiPoint(line.iter().copied().take(3).collect()))
}

fn angle_between(a: f64, b: f64) -> f64 {
    (((a - b) % 360.0) + 540.0) % 360.0 - 180.0
}
