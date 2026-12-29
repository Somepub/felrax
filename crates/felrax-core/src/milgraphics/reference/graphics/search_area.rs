use crate::milgraphics::reference::core::js::sign;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};

const ARM: [[f64; 2]; 3] = [[0.443, 0.137], [0.463, -0.041], [1.0, 0.0]];
const DEFAULT_VEE_DEGREES: f64 = 60.0;

pub fn graphics(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    let coords = as_search_vee(line_of(base)?);
    let &[first, apex, .., second] = coords.as_slice() else {
        return Ok(Geom::MultiLineString(vec![coords]));
    };
    Ok(Geom::MultiLineString(vec![
        arm(apex, first, outward_sign(apex, first, second)),
        arm(apex, second, outward_sign(apex, second, first)),
    ]))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    let coords = as_search_vee(line_of(base)?);
    Ok(Geom::MultiPoint(if coords.len() < 3 {
        Vec::new()
    } else {
        vec![coords[coords.len() / 2]]
    }))
}

fn as_search_vee(coords: &[P]) -> Line {
    let &[end, apex] = coords else {
        return coords.to_vec();
    };
    let length = turf::distance(apex, end);
    if !length.is_finite() || length <= 0.0 {
        return coords.to_vec();
    }
    let bearing = turf::bearing(apex, end);
    let swung = turf::destination(apex, length, bearing + DEFAULT_VEE_DEGREES);
    vec![end, apex, swung]
}

fn arm(apex: P, tip: P, outward: f64) -> Line {
    let length = turf::distance(apex, tip);
    if !length.is_finite() || length <= 0.0 {
        return vec![apex, tip];
    }
    let bearing = turf::bearing(apex, tip);
    let mut line = vec![apex];
    line.extend(ARM.map(|[along, across]| {
        let on = turf::destination(apex, length * along, bearing);
        if across == 0.0 {
            return on;
        }
        let side = bearing + 90.0 * outward * sign(across);
        turf::destination(on, length * across.abs(), side)
    }));
    line
}

fn outward_sign(apex: P, tip: P, other: P) -> f64 {
    let cross =
        (tip[0] - apex[0]) * (other[1] - apex[1]) - (tip[1] - apex[1]) * (other[0] - apex[0]);
    if cross >= 0.0 { 1.0 } else { -1.0 }
}
