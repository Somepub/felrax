use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_with;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};

const ABATIS_HEIGHT_RATIO: f64 = 0.588;

fn path(coords: &[P], opts: &Options) -> Drawn<Option<Line>> {
    let total = turf::length(coords);
    if !total.is_finite() || total <= 0.0 {
        return Ok(None);
    }
    let span = opts.size.unwrap_or(0.0).max(0.0).min(total / 2.0);
    if span <= 0.0 {
        return Ok(None);
    }
    let start = coords[0];
    let mid = turf::along(coords, span / 2.0)?;
    let foot = turf::along(coords, span)?;
    let turn = if opts.mirrored == Some(true) {
        90.0
    } else {
        -90.0
    };
    let apex = turf::destination(
        mid,
        span * ABATIS_HEIGHT_RATIO,
        turf::bearing(start, foot) + turn,
    );
    let mut out = vec![start, apex];
    out.extend(turf::line_slice_along(coords, span, total)?);
    Ok(Some(out))
}

pub fn abatis_graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let coords = line_with(base, 2)?;
    Ok(Geom::MultiLineString(vec![
        path(coords, opts)?.unwrap_or_else(|| coords.to_vec()),
    ]))
}
