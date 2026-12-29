use crate::milgraphics::reference::core::geometry::get_block_arrow;
use crate::milgraphics::reference::core::js::sign;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options};
use std::f64::consts::PI;

fn lines(base: &Geom, opts: &Options) -> Drawn<(Line, Line)> {
    let coords = line_of(base)?;
    let &[top, bottom, stem_end, ..] = coords else {
        let mut legacy = coords.to_vec();
        legacy.reverse();
        let arrow = get_block_arrow(&legacy, opts.size.unwrap_or(f64::NAN))?;
        let split = arrow.len() - 2;
        return Ok((arrow[..split].to_vec(), arrow[split..].to_vec()));
    };
    let middle = turf::midpoint(top, bottom);
    let bar = turf::bearing(top, bottom);
    let span = turf::distance(middle, stem_end);
    let across = span * (((turf::bearing(middle, stem_end) - bar) * PI) / 180.0).sin();
    if !across.is_finite() {
        return Ok((vec![middle, middle], vec![top, bottom]));
    }
    let squared = turf::destination(middle, across.abs(), bar + sign(across) * 90.0);
    Ok((vec![squared, middle], vec![top, bottom]))
}

pub fn block_graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    lines(base, opts).map(|(stem, bar)| Geom::MultiLineString(vec![stem, bar]))
}

pub fn block_labels(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let (stem, _) = lines(base, opts)?;
    stem.first()
        .map(|&at| Geom::MultiPoint(vec![at]))
        .ok_or(CannotDraw)
}
