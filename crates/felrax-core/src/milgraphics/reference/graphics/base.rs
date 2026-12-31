use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, P};

pub fn line_of(base: &Geom) -> Drawn<&[P]> {
    base.as_line().map(Vec::as_slice).ok_or(CannotDraw)
}

pub fn line_with(base: &Geom, minimum: usize) -> Drawn<&[P]> {
    line_of(base).and_then(|line| {
        if line.len() < minimum {
            Err(CannotDraw)
        } else {
            Ok(line)
        }
    })
}

pub fn point_of(base: &Geom) -> Drawn<P> {
    base.as_point().ok_or(CannotDraw)
}

pub fn polygon_of(base: &Geom) -> Drawn<&[Vec<P>]> {
    base.as_polygon()
        .filter(|rings| rings.first().is_some_and(|ring| ring.len() >= 4))
        .map(Vec::as_slice)
        .ok_or(CannotDraw)
}
