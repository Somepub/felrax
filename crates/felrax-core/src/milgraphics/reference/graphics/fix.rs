use crate::milgraphics::reference::core::geometry::{create_arrow_head_polygon, unit_vector};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_with;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options, P};

const AMPLITUDE_RATIO: f64 = 0.85;
const LEAD_RATIO: f64 = 1.6;
const TAIL_RATIO: f64 = 2.6;
const MAX_LEAD_SHARE: f64 = 0.22;
const MAX_TAIL_SHARE: f64 = 0.3;
const MIN_APEXES: f64 = 3.0;
const MAX_APEXES: f64 = 200_000.0;
const ARROW_RATIO: f64 = 1.5;
const FALLBACK_STEP_SHARE: f64 = 15.0 / 145.0;

fn zigzag(p0: P, p1: P, total: f64, step: f64) -> Drawn<Line> {
    let lead = (step * LEAD_RATIO).min(total * MAX_LEAD_SHARE);
    let tail = (step * TAIL_RATIO).min(total * MAX_TAIL_SHARE);
    let band = (total - lead - tail).max(0.0);
    let fits = (band / step).floor();
    let apexes = MIN_APEXES.max(if fits % 2.0 == 0.0 { fits - 1.0 } else { fits });
    if apexes > MAX_APEXES {
        return Err(CannotDraw);
    }
    let used = apexes * step;
    let start = lead + (band - used).max(0.0) / 2.0;
    let bearing = turf::bearing(p0, p1);
    let along = |distance: f64| turf::along(&[p0, p1], total.min(distance).max(0.0));
    let mut path = vec![p0, along(start)?];
    for i in 0..apexes as usize {
        let side = if i % 2 == 0 { 1.0 } else { -1.0 };
        path.push(turf::destination(
            along(start + (i as f64 + 0.5) * step)?,
            step * AMPLITUDE_RATIO,
            bearing + side * 90.0,
        ));
    }
    path.extend([along(start + used)?, p1]);
    Ok(path)
}

pub fn graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let line = line_with(base, 2)?;
    let (p0, p1) = (line[0], line[1]);
    let total = turf::distance(p0, p1);
    let step = opts
        .size
        .filter(|&size| size > 0.0)
        .unwrap_or(total * FALLBACK_STEP_SHARE);
    if !(total > 0.0 && step > 0.0) {
        return Ok(Geom::Collection(vec![base.clone()]));
    }
    Ok(Geom::Collection(vec![
        Geom::LineString(zigzag(p0, p1, total, step)?),
        Geom::Polygon(create_arrow_head_polygon(
            p1,
            unit_vector(p0, p1),
            step * ARROW_RATIO,
        )),
    ]))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_with(base, 1).map(|line| Geom::MultiPoint(vec![line[0]]))
}
