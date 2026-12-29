use crate::milgraphics::reference::core::anchors::{square_onto_bisector, support_by_fire_anchors};
use crate::milgraphics::reference::core::geometry::{
    compute_arrowhead_points, get_attack_by_fire_symbol,
};
use crate::milgraphics::reference::core::js::sign_or;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options, P};
use std::f64::consts::PI;

const FIRE_POSITION_BAR_RATIO: f64 = 0.45;
const SBF_FEATHER_RATIO: f64 = 0.95;
const SBF_ARROWHEAD_RATIO: f64 = 0.52;

pub fn fire_position_anchors(clicks: &[P]) -> Option<Line> {
    let &[tip, click, ref rest @ ..] = clicks else {
        return None;
    };
    if let Some(&two) = rest.first() {
        return square_onto_bisector(tip, click, two).map(|squared| vec![squared, click, two]);
    }
    let span = turf::distance(tip, click);
    if !span.is_finite() || span <= 0.0 {
        return None;
    }
    let shaft = span / (1.0 + FIRE_POSITION_BAR_RATIO * FIRE_POSITION_BAR_RATIO).sqrt();
    let skew = (FIRE_POSITION_BAR_RATIO.atan() * 180.0) / PI;
    let middle = turf::destination(tip, shaft, turf::bearing(tip, click) - skew);
    let back = turf::distance(middle, click);
    let away = turf::bearing(middle, click) + 180.0;
    Some(vec![tip, click, turf::destination(middle, back, away)])
}

fn support_by_fire([rear_left, rear_right, tip_left, tip_right]: [P; 4]) -> Vec<Line> {
    let bar = turf::bearing(rear_left, rear_right);
    let bar_half = turf::distance(rear_left, rear_right) / 2.0;
    let to_tip = turf::bearing(rear_left, tip_left);
    let side = sign_or((((to_tip - bar) * PI) / 180.0).sin(), 1.0);
    let feather =
        |from: P, bearing: f64| turf::destination(from, bar_half * SBF_FEATHER_RATIO, bearing);
    let head = bar_half * SBF_ARROWHEAD_RATIO;
    vec![
        vec![
            feather(rear_left, bar + 180.0 + 45.0 * side),
            rear_left,
            rear_right,
            feather(rear_right, bar - 45.0 * side),
        ],
        vec![rear_left, tip_left],
        compute_arrowhead_points(rear_left, tip_left, head, 45.0),
        vec![rear_right, tip_right],
        compute_arrowhead_points(rear_right, tip_right, head, 45.0),
    ]
}

pub fn fire_position_graphics(name: Name, base: &Geom, _opts: &Options) -> Drawn {
    let coords = line_of(base)?;
    if name == Name::AttackByFire {
        let Some(points) = fire_position_anchors(coords) else {
            return Ok(Geom::MultiLineString(Vec::new()));
        };
        let middle = turf::midpoint(points[1], points[2]);
        let half = turf::distance(points[1], points[2]) / 2.0;
        return Ok(Geom::MultiLineString(get_attack_by_fire_symbol(
            middle, points[0], half,
        )));
    }
    let points = support_by_fire_anchors(coords).ok_or(CannotDraw)?;
    let corners: [P; 4] = points.try_into().map_err(|_| CannotDraw)?;
    Ok(Geom::MultiLineString(support_by_fire(corners)))
}
