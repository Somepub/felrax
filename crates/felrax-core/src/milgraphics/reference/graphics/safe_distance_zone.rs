use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::dash_fit::closed_ring;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};

const CIRCLE_STEPS: usize = 72;

pub fn graphics(name: Name, base: &Geom, _opts: &Options) -> Drawn {
    let coords = line_of(base)?;
    let rings = if name == Name::MinimumSafeDistanceZone {
        circles(coords)
    } else {
        traced_pair(coords)
    };
    Ok(Geom::MultiLineString(
        rings.unwrap_or_else(|| vec![coords.to_vec()]),
    ))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_of(base).map(|coords| Geom::MultiPoint(coords.iter().copied().take(1).collect()))
}

fn circles(coords: &[P]) -> Option<Vec<Line>> {
    let &[center, first, second, ..] = coords else {
        return None;
    };
    let mut radii = [first, second].map(|point| turf::distance(center, point));
    radii.sort_by(f64::total_cmp);
    Some(
        radii
            .into_iter()
            .map(|radius| turf::circle(center, radius, CIRCLE_STEPS))
            .collect(),
    )
}

fn traced_pair(coords: &[P]) -> Option<Vec<Line>> {
    let half = coords.len() / 2;
    (half >= 3).then(|| {
        vec![
            closed_ring(&coords[..half]),
            closed_ring(&coords[half..half * 2]),
        ]
    })
}
