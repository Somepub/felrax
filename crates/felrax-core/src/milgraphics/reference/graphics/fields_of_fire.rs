use crate::milgraphics::reference::core::geometry::compute_arrowhead_points;
use crate::milgraphics::reference::core::js::truthy_or;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_with;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};

const DEFAULT_VEE_DEGREES: f64 = 90.0;

pub fn as_vee(coords: &[P]) -> Line {
    let &[end, apex] = coords else {
        return coords.to_vec();
    };
    let length = turf::distance(apex, end);
    if !length.is_finite() || length <= 0.0 {
        return coords.to_vec();
    }
    vec![
        end,
        apex,
        turf::destination(apex, length, turf::bearing(apex, end) + DEFAULT_VEE_DEGREES),
    ]
}

pub fn fields_of_fire_graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let coords = as_vee(line_with(base, 1)?);
    if coords.len() < 3 {
        return Ok(Geom::MultiLineString(vec![coords]));
    }
    let size = truthy_or(opts.size, 1.0);
    let start = compute_arrowhead_points(coords[1], coords[0], -size, 135.0);
    let end = compute_arrowhead_points(coords[1], coords[2], -size, 135.0);
    Ok(Geom::MultiLineString(vec![coords, start, end]))
}

pub fn fields_of_fire_labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    let coords = as_vee(line_with(base, 1)?);
    Ok(Geom::MultiPoint(vec![coords[0], coords[coords.len() - 1]]))
}
