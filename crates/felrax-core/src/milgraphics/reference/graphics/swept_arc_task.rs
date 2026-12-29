use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};

const CIRCLE_STEPS: usize = 64;
const ARC_STEPS: usize = 40;

fn circle_of(center: P, edge: P) -> Line {
    turf::circle(center, turf::distance(center, edge), CIRCLE_STEPS)
}

fn arc_through(start: P, through: P, end: P) -> Line {
    let control = |axis: usize| 2.0 * through[axis] - (start[axis] + end[axis]) / 2.0;
    let (cx, cy) = (control(0), control(1));
    (0..=ARC_STEPS)
        .map(|i| {
            let t = i as f64 / ARC_STEPS as f64;
            let u = 1.0 - t;
            [
                u * u * start[0] + 2.0 * u * t * cx + t * t * end[0],
                u * u * start[1] + 2.0 * u * t * cy + t * t * end[1],
            ]
        })
        .collect()
}

pub fn graphics(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    Ok(Geom::MultiLineString(match line_of(base)? {
        &[center, edge, middle, tip, ..] => {
            vec![circle_of(center, edge), arc_through(edge, middle, tip)]
        }
        &[center, edge, next] => vec![circle_of(center, edge), vec![edge, next]],
        &[center, edge] => vec![circle_of(center, edge)],
        short => vec![short.to_vec()],
    }))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    Ok(Geom::MultiPoint(match line_of(base)? {
        &[center, _, middle, _, ..] => vec![center, middle],
        short => short.to_vec(),
    }))
}
