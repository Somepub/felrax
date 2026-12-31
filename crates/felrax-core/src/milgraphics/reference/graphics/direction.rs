use crate::milgraphics::reference::core::geometry::{
    compute_arrowhead_points, create_direction_of_feint_attack_arrow,
    create_direction_of_main_attack_arrow, feint_chevron_steps, get_perpendicular_point,
};
use crate::milgraphics::reference::core::js::truthy_or;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::{line_of, line_with};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::lerp;
use crate::milgraphics::reference::types::{Drawn, Geom, Line, Options, P};
use std::f64::consts::FRAC_1_SQRT_2;

const DEFAULT_SIZE: f64 = 20.0;
const OUTER_CHEVRON_LEAD: f64 = 0.6;
const FEINT_HAS_MAIN_HEAD: bool = true;

fn pulled_back(coords: &[P], meters: f64) -> Line {
    let mut moved = coords.to_vec();
    if let &[.., previous, last] = coords
        && meters > 0.0
    {
        let back = meters.min(turf::distance(previous, last) * 0.8);
        if back > 0.0 {
            moved[coords.len() - 1] = turf::destination(last, back, turf::bearing(last, previous));
        }
    }
    moved
}

fn last_arrowhead(coords: &[P], size: f64) -> Line {
    compute_arrowhead_points(
        coords[coords.len() - 2],
        coords[coords.len() - 1],
        size,
        45.0,
    )
}

fn bowtie(coords: &[P], size: f64) -> Vec<Line> {
    let (start, next) = (coords[0], coords[1]);
    let glyph_half = 0.5 * size;
    let length = turf::distance(start, next);
    if length == 0.0 {
        return Vec::new();
    }
    let arrowhead_reach = if coords.len() == 2 {
        size * FRAC_1_SQRT_2
    } else {
        0.0
    };
    let usable = length - arrowhead_reach - 0.25 * size;
    if usable <= 0.0 {
        return Vec::new();
    }
    let (half, center) = if 2.0 * glyph_half > usable {
        (glyph_half * (usable / (2.0 * glyph_half)), usable / 2.0)
    } else {
        (
            glyph_half,
            (2.5 * size).min(usable - glyph_half).max(glyph_half),
        )
    };
    let at = |distance: f64| lerp(start, next, distance / length);
    let middle = at(center);
    [center - half, center + half]
        .map(|distance| {
            let edge = at(distance);
            let top = get_perpendicular_point(edge, start, half);
            let bottom = get_perpendicular_point(edge, start, -half);
            vec![top, bottom, middle, top]
        })
        .to_vec()
}

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let coords = line_with(base, 2)?;
    let size = truthy_or(opts.size, DEFAULT_SIZE);
    let lines = match name {
        Name::DirectionOfMainAttack => {
            let shaft = pulled_back(coords, size * OUTER_CHEVRON_LEAD);
            let arrow = create_direction_of_main_attack_arrow(&shaft, size)?;
            vec![shaft, arrow]
        }
        Name::DirectionOfMainAttackFeint => {
            let steps = feint_chevron_steps(FEINT_HAS_MAIN_HEAD);
            let shaft = pulled_back(coords, size * OUTER_CHEVRON_LEAD * steps);
            let arrows = create_direction_of_feint_attack_arrow(&shaft, size, FEINT_HAS_MAIN_HEAD)?;
            [vec![shaft], arrows].concat()
        }
        Name::AviationDirectionOfAttack => {
            let mut lines = vec![coords.to_vec(), last_arrowhead(coords, size)];
            lines.extend(bowtie(coords, size));
            lines
        }
        _ => vec![coords.to_vec(), last_arrowhead(coords, size)],
    };
    Ok(Geom::MultiLineString(lines))
}

pub fn labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_of(base).map(|line| Geom::MultiPoint(line.iter().copied().take(2).collect()))
}
