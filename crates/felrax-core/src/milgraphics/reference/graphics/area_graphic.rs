use crate::milgraphics::reference::core::anchors::rectangle_from_axis;
use crate::milgraphics::reference::core::families::is_rectangular;
use crate::milgraphics::reference::core::geometry::get_polygon_center;
use crate::milgraphics::reference::graphics::base::{line_of, polygon_of};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::{
    Gap, gap_fits, joined_at_seam, lerp, path_length, segment_length, split_at_corners,
    split_path_around_all,
};
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options, P};

const METERS_PER_DEGREE: f64 = 111_320.0;
const RECTANGLE_DEFAULT_HALF_WIDTH: f64 = 500.0;

fn axis(base: &Geom) -> Drawn<(P, P)> {
    match line_of(base)? {
        [] => Err(CannotDraw),
        [only] => Ok((*only, *only)),
        [first, .., last] => Ok((*first, *last)),
    }
}

fn hostile_outline(rings: &[Line], opts: &Options) -> Geom {
    let gap = (2.0 * opts.size.unwrap_or(1.0)) / METERS_PER_DEGREE;
    let (outline, labels) = label_gaps(&rings[0], opts.rotation, gap);
    Geom::Collection(vec![
        Geom::MultiLineString(outline),
        Geom::MultiPoint(labels),
    ])
}

fn label_gaps(ring: &[P], rotation: f64, gap: f64) -> (Vec<Line>, Vec<P>) {
    if ring.len() < 3 {
        return (Vec::new(), Vec::new());
    }
    let (sin, cos) = rotation.sin_cos();
    let mut highest = (f64::NEG_INFINITY, None);
    let mut lowest = (f64::INFINITY, None);
    for (i, pair) in ring.windows(2).enumerate() {
        let middle = lerp(pair[0], pair[1], 0.5);
        let along = middle[0] * cos + middle[1] * sin;
        if along > highest.0 {
            highest = (along, Some(i));
        }
        if along < lowest.0 {
            lowest = (along, Some(i));
        }
    }
    let (highest, lowest) = match (highest.1, lowest.1) {
        (Some(highest), Some(lowest)) if highest != lowest => (highest, lowest),
        _ => {
            return (ring.windows(2).map(<[P]>::to_vec).collect(), Vec::new());
        }
    };
    let count = ring.len() - 1;
    let gapped: Vec<usize> = [highest.min(lowest), highest.max(lowest)]
        .into_iter()
        .filter(|&i| gap_fits(ring, i, 0.5, gap / 2.0, true))
        .collect();
    let start = if gapped.is_empty() {
        0
    } else {
        (highest + ((lowest + count - highest) % count) / 2) % count
    };
    let walk: Line = (0..=count).map(|j| ring[(start + j) % count]).collect();
    let mut gaps = Vec::new();
    let mut labels = Vec::new();
    for i in gapped {
        let (a, b) = (ring[i], ring[i + 1]);
        let along = (i + count - start) % count;
        gaps.push(Gap {
            at: path_length(&walk[..=along]) + segment_length(a, b) / 2.0,
            half_gap: gap / 2.0,
        });
        labels.push([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
    }
    let runs = if gaps.is_empty() {
        vec![walk]
    } else {
        joined_at_seam(split_path_around_all(&walk, &gaps), &walk)
    };
    let mut outline: Vec<Line> = runs.iter().flat_map(|run| split_at_corners(run)).collect();
    outline.retain(|run| run.len() > 1);
    (outline, labels)
}

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    if is_rectangular(name) && !matches!(base, Geom::Polygon(_)) {
        let (p1, p2) = axis(base)?;
        let half_width = opts
            .radius
            .filter(|&radius| radius > 0.0)
            .unwrap_or(RECTANGLE_DEFAULT_HALF_WIDTH);
        return Ok(Geom::Polygon(vec![rectangle_from_axis(p1, p2, half_width)]));
    }
    let rings = polygon_of(base)?.to_vec();
    Ok(match name {
        Name::Encirclement if opts.hostile => hostile_outline(&rings, opts),
        Name::Encirclement => Geom::MultiLineString(rings),
        _ => Geom::Polygon(rings),
    })
}

pub fn labels(name: Name, base: &Geom, _opts: &Options) -> Drawn {
    if is_rectangular(name) && !matches!(base, Geom::Polygon(_)) {
        let (p1, p2) = axis(base)?;
        return Ok(Geom::Point([(p1[0] + p2[0]) / 2.0, (p1[1] + p2[1]) / 2.0]));
    }
    Ok(Geom::Point(get_polygon_center(polygon_of(base)?)))
}
