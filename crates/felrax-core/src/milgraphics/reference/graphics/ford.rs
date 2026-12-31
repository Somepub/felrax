use crate::milgraphics::reference::core::geometry::{
    compute_parallel_line_string, generate_zig_zag,
};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::graphics::bridge::rails_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};

const FORD_GAP_TO_DASH: f64 = 0.25;

fn three_dashes(bar: &[P]) -> Drawn<Vec<Line>> {
    let total = turf::length(bar);
    if total.is_nan() || total <= 0.0 {
        return Ok(vec![bar.to_vec()]);
    }
    let dash = total / (3.0 + 2.0 * FORD_GAP_TO_DASH);
    let gap = dash * FORD_GAP_TO_DASH;
    [0.0, 1.0, 2.0]
        .into_iter()
        .map(|i| {
            let start = i * (dash + gap);
            turf::line_slice_along(bar, start, total.min(start + dash))
        })
        .collect()
}

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let (centre, half) = rails_of(line_of(base)?, 3, opts);
    let mut lines = three_dashes(&compute_parallel_line_string(&centre, half)?)?;
    lines.extend(three_dashes(&compute_parallel_line_string(
        &centre, -half,
    )?)?);
    if name == Name::FordDifficult {
        lines.push(generate_zig_zag(&centre, 10.0, half / 2.5, 5)?);
    }
    Ok(Geom::MultiLineString(lines))
}

pub fn labels(_name: Name, _base: &Geom, _opts: &Options) -> Drawn {
    Ok(Geom::MultiPoint(Vec::new()))
}
