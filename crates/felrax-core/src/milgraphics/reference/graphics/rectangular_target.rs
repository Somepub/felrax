use crate::milgraphics::reference::core::anchors::rectangle_from_axis;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::point_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Options};

const DEFAULT_LENGTH_M: f64 = 2000.0;
const DEFAULT_HALF_WIDTH_M: f64 = 500.0;

pub fn graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let center = point_of(base)?;
    let stated = |value: Option<f64>, fallback| value.filter(|&v| v > 0.0).unwrap_or(fallback);
    let half = stated(opts.length, DEFAULT_LENGTH_M) / 2.0;
    let half_width = stated(opts.radius, DEFAULT_HALF_WIDTH_M);
    let attitude = 90.0 - opts.rotation;
    let p1 = turf::destination(center, half, attitude + 180.0);
    let p2 = turf::destination(center, half, attitude);
    Ok(Geom::Polygon(vec![rectangle_from_axis(p1, p2, half_width)]))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    point_of(base).map(Geom::Point)
}
