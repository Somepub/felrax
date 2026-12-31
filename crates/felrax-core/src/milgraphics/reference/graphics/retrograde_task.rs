use crate::milgraphics::reference::core::geometry::{
    compute_arrowhead_points, create_s_curve, get_cane_arrow,
};
use crate::milgraphics::reference::core::js::sign;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::{line_of, line_with};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};
use std::f64::consts::PI;

const ARC_STEPS: usize = 64;
const S_CURVE_STEPS: usize = 12;

struct Frame {
    tip: P,
    join: P,
    far: P,
    axis: f64,
}

fn frame(coords: &[P]) -> Option<Frame> {
    let &[first, .., join, tip] = coords else {
        return None;
    };
    let axis = turf::bearing(join, tip);
    let reach = turf::distance(join, first);
    let toward = turf::bearing(join, first);
    let across = reach * (((toward - axis) * PI) / 180.0).sin();
    if !across.is_finite() || across == 0.0 {
        return None;
    }
    let far = turf::destination(join, across.abs(), axis + sign(across) * 90.0);
    Some(Frame {
        tip,
        join,
        far,
        axis,
    })
}

fn arc(centre: P, radius: f64, join: P, axis: f64) -> Line {
    let from_centre = turf::bearing(centre, join);
    let apex = (((axis + 180.0 - from_centre) % 360.0) + 360.0) % 360.0;
    if apex < 180.0 {
        return turf::line_arc(centre, radius, from_centre, from_centre + 180.0, ARC_STEPS);
    }
    let mut swept = turf::line_arc(
        centre,
        radius,
        from_centre + 180.0,
        from_centre + 360.0,
        ARC_STEPS,
    );
    swept.reverse();
    swept
}

fn retrograde(coords: &[P], opts: &Options) -> Drawn<Vec<Line>> {
    let Some(Frame {
        tip,
        join,
        far,
        axis,
    }) = frame(coords)
    else {
        return get_cane_arrow(
            coords,
            opts.size.unwrap_or(f64::NAN),
            opts.mirrored.unwrap_or(false),
        );
    };
    let centre = turf::midpoint(join, far);
    let radius = turf::distance(join, far) / 2.0;
    let head = compute_arrowhead_points(join, tip, opts.size.unwrap_or(radius).abs(), 45.0);
    Ok(vec![vec![join, tip], head, arc(centre, radius, join, axis)])
}

fn exfiltrate(coords: &[P], opts: &Options) -> Vec<Line> {
    let &[start, middle, end, ..] = coords else {
        return vec![coords.to_vec()];
    };
    let path = create_s_curve(start, end, middle, S_CURVE_STEPS);
    let run = turf::distance(start, end);
    let head = opts.size.unwrap_or(f64::INFINITY).min(run / 6.0);
    let arrowhead =
        compute_arrowhead_points(path[path.len() - 2], path[path.len() - 1], head, 45.0);
    vec![path, arrowhead]
}

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let coords = line_of(base)?;
    match name {
        Name::Exfiltrate | Name::Infiltration => Ok(exfiltrate(coords, opts)),
        _ => retrograde(coords, opts),
    }
    .map(Geom::MultiLineString)
}

pub fn labels(name: Name, base: &Geom, _opts: &Options) -> Drawn {
    let coords = line_with(base, 1)?;
    if !matches!(name, Name::Exfiltrate | Name::Infiltration) {
        return Ok(Geom::Point(coords[0]));
    }
    Ok(Geom::MultiPoint(match coords {
        &[start, middle, end, ..] => create_s_curve(start, end, middle, S_CURVE_STEPS)
            .into_iter()
            .take(2)
            .collect(),
        short => short.to_vec(),
    }))
}
