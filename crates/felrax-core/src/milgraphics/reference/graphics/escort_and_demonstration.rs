use crate::milgraphics::reference::core::anchors::{
    PARALLEL_LEGS_HALF_OPENING, anchors_for_parallel_legs, hairpin_anchors,
    parallel_legs_from_anchors, to_degrees, turn_bulges_left,
};
use crate::milgraphics::reference::core::geometry::create_semicircle;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_with;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Options, P};

const TURN_STEPS: usize = 32;
const DEMONSTRATION_DEFAULT_SIZE: f64 = 1000.0;

fn demonstration_points(coords: &[P], opts: &Options) -> Drawn<[P; 4]> {
    let points = if let Some(anchors) = hairpin_anchors(coords) {
        anchors
    } else if coords.len() >= 4 {
        coords[..4].to_vec()
    } else {
        let (tip, size, rotation) = parallel_legs_from_anchors(coords).map_or_else(
            || {
                let size = opts.size.filter(|&size| size > 0.0);
                (
                    coords[0],
                    size.unwrap_or(DEMONSTRATION_DEFAULT_SIZE),
                    opts.rotation,
                )
            },
            |(tip, size, angle)| (tip, size, to_degrees(angle)),
        );
        anchors_for_parallel_legs(tip, size, rotation, PARALLEL_LEGS_HALF_OPENING)
    };
    points.try_into().map_err(|_| CannotDraw)
}

fn demonstration(coords: &[P], opts: &Options) -> Drawn {
    let [tip1, bend1, bend2, tip2] = demonstration_points(coords, opts)?;
    let turn = create_semicircle(
        bend1,
        bend2,
        turf::bearing(bend1, bend2),
        turf::distance(bend1, bend2) / 2.0,
        TURN_STEPS,
        turn_bulges_left(tip1, bend1, bend2),
    )?;
    Ok(Geom::MultiLineString(vec![
        vec![tip1, bend1],
        turn,
        vec![bend2, tip2],
    ]))
}

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let coords = line_with(base, 1)?;
    match name {
        Name::Demonstration => demonstration(coords, opts),
        _ => Ok(Geom::LineString(match coords {
            &[_, start, end, ..] => vec![start, end],
            short => short.to_vec(),
        })),
    }
}

pub fn labels(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let coords = line_with(base, 1)?;
    match name {
        Name::Demonstration => {
            let [tip, bend, ..] = demonstration_points(coords, opts)?;
            Ok(Geom::MultiPoint(vec![tip, bend]))
        }
        _ => Ok(Geom::MultiPoint(vec![coords[0]])),
    }
}
