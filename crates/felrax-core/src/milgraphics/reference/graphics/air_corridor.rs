use crate::milgraphics::reference::core::geometry::{compute_outer_tangents, create_circle};
use crate::milgraphics::reference::core::js::truthy_or;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options, P};

const DEFAULT_RADIUS: f64 = 20.0;

fn rail_bearing(coords: &[P], i: usize) -> f64 {
    let bearing =
        |j: usize| (coords[j] != coords[j + 1]).then(|| turf::bearing(coords[j], coords[j + 1]));
    (i + 1..coords.len() - 1)
        .find_map(bearing)
        .or_else(|| (0..i).rev().find_map(bearing))
        .unwrap_or(90.0)
}

fn zero_length_rails(center: P, radius: f64, bearing: f64) -> Vec<Line> {
    [90.0, -90.0]
        .map(|turn| vec![turf::destination(center, radius, bearing + turn); 2])
        .to_vec()
}

fn rails(coords: &[P], radius: f64) -> Drawn<Vec<Line>> {
    let mut segments = Vec::new();
    for (i, pair) in coords.windows(2).enumerate() {
        let tangents = if pair[0] == pair[1] {
            zero_length_rails(pair[0], radius, rail_bearing(coords, i))
        } else {
            compute_outer_tangents(pair[0], pair[1], radius)?
        };
        if tangents.is_empty() {
            return Err(CannotDraw);
        }
        segments.extend(tangents);
    }
    Ok(segments)
}

pub fn graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let coords = line_of(base)?;
    let radius = truthy_or(opts.radius, DEFAULT_RADIUS);
    let mut members = vec![Geom::MultiLineString(rails(coords, radius)?)];
    members.extend(
        coords
            .iter()
            .map(|&center| Geom::Polygon(create_circle(center, radius))),
    );
    Ok(Geom::Collection(members))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_of(base).map(|line| Geom::MultiPoint(line.to_vec()))
}
