use crate::milgraphics::reference::core::geometry::{
    get_breach_arrow, get_bypass_arrow, get_clear_graphic, get_penetration_arrow_graphic,
};
use crate::milgraphics::reference::core::js::sign_or;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_with;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Options, P};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrontEdge {
    pub axis: [P; 2],
    pub half: f64,
    pub edge_bearing: f64,
    pub side: f64,
}

pub const END_TICK_SHARE: f64 = 0.2;
const ARROW_SPACING_RATIO: f64 = 0.36;
const PENETRATION_FRONT_HALF_RATIO: f64 = 3.0;

fn front_edge_from_anchors(coords: &[P]) -> Option<FrontEdge> {
    let &[one, two, rear, ..] = coords else {
        return None;
    };
    let height = turf::distance(one, two);
    if !height.is_finite() || height <= 0.0 {
        return None;
    }
    let edge_bearing = turf::bearing(one, two);
    let front_mid = turf::destination(one, height / 2.0, edge_bearing);
    let mid_bearing = turf::bearing(front_mid, two);
    let reach = turf::distance(front_mid, rear);
    let to_rear = turf::bearing(front_mid, rear);
    let across = reach * ((to_rear - mid_bearing) * (PI / 180.0)).sin();
    if !across.is_finite() || across == 0.0 {
        return None;
    }
    let side = sign_or(across, 1.0);
    let rear_mid = turf::destination(front_mid, across.abs(), mid_bearing + side * 90.0);
    Some(FrontEdge {
        axis: [rear_mid, front_mid],
        half: height / 2.0,
        edge_bearing,
        side,
    })
}

pub fn front_edge_frame(base: &Geom, size: Option<f64>) -> Drawn<FrontEdge> {
    let coords = line_with(base, 1)?;
    Ok(front_edge_from_anchors(coords).unwrap_or_else(|| {
        let axis = [coords[coords.len() - 1], coords[0]];
        FrontEdge {
            axis,
            half: size.unwrap_or(f64::NAN),
            edge_bearing: if coords.len() >= 2 {
                turf::bearing(axis[0], axis[1]) + 90.0
            } else {
                0.0
            },
            side: 1.0,
        }
    }))
}

pub fn front_edge_labels(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    front_edge_frame(base, opts.size).map(|frame| Geom::MultiPoint(vec![frame.axis[0]]))
}

pub fn front_edge_graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let FrontEdge { axis, half, .. } = front_edge_frame(base, opts.size)?;
    let (top, mut lines) = match name {
        Name::Breach => (
            get_breach_arrow(&axis, -half, 45.0, -135.0, END_TICK_SHARE)?,
            get_breach_arrow(&axis, half, 135.0, -45.0, END_TICK_SHARE)?,
        ),
        Name::Canalize => (
            get_breach_arrow(&axis, -half, 135.0, -45.0, END_TICK_SHARE)?,
            get_breach_arrow(&axis, half, 45.0, -135.0, END_TICK_SHARE)?,
        ),
        Name::Bypass => (
            get_bypass_arrow(&axis, -half)?,
            get_bypass_arrow(&axis, half)?,
        ),
        Name::Clear => {
            return get_clear_graphic(&axis, half * 2.0 * ARROW_SPACING_RATIO, Some(half))
                .map(Geom::MultiLineString);
        }
        _ => {
            return get_penetration_arrow_graphic(&axis, half / PENETRATION_FRONT_HALF_RATIO)
                .map(Geom::MultiLineString);
        }
    };
    let connector = vec![top[0][0], lines[0][0]];
    lines.extend(top);
    lines.push(connector);
    Ok(Geom::MultiLineString(lines))
}
