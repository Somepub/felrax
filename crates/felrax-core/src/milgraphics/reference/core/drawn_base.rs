use crate::milgraphics::reference::core::anchors::{
    across, anchors_for_bow, anchors_for_run_and_arc, arc_and_arrow_anchors_from_clicks,
    bow_from_anchors, hairpin_anchors, hook_anchors_from_clicks, parallel_rail_anchors,
    run_and_arc_from_anchors, step_across, support_by_fire_anchors, to_degrees,
};
use crate::milgraphics::reference::core::axis_width::{generator_order, square_width_point};
use crate::milgraphics::reference::core::families::{
    carries_width_point_in_base, is_field_of_fire,
};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::additional_mission_tasks::fire_position_anchors;
use crate::milgraphics::reference::graphics::exploitation::exploitation_anchors;
use crate::milgraphics::reference::graphics::fields_of_fire::as_vee;
use crate::milgraphics::reference::graphics::roadblock_complete::clamp_roadblock_base;
use crate::milgraphics::reference::graphics::security_operation::security_operation_anchors;
use crate::milgraphics::reference::name::Name::{self, *};
use crate::milgraphics::reference::types::{Line, P};

const DUPLICATE_EPSILON: f64 = 1e-7;

fn same_position(a: P, b: P) -> bool {
    (a[0] - b[0]).abs() < DUPLICATE_EPSILON && (a[1] - b[1]).abs() < DUPLICATE_EPSILON
}

pub fn normalize_drawn_base(name: Name, coordinates: &[P]) -> Line {
    if coordinates.len() < 2 {
        return coordinates.to_vec();
    }
    let deduped: Line = coordinates
        .iter()
        .enumerate()
        .filter(|&(i, &point)| i == 0 || !same_position(point, coordinates[i - 1]))
        .map(|(_, &point)| point)
        .collect();
    if is_field_of_fire(name) {
        return generator_order(name, &as_vee(&generator_order(name, &deduped)));
    }
    if let Some(placed) = anchors_from_clicks(name, &deduped) {
        return placed;
    }
    if name == Escort && deduped.len() >= 3 {
        let middle = [
            (deduped[1][0] + deduped[2][0]) / 2.0,
            (deduped[1][1] + deduped[2][1]) / 2.0,
        ];
        let mut out = deduped;
        if !same_position(middle, out[0]) {
            out[0] = middle;
        }
        return out;
    }
    if carries_width_point_in_base(name) {
        return square_width_point(name, &deduped);
    }
    deduped
}

fn anchors_from_clicks(name: Name, clicks: &[P]) -> Option<Line> {
    match name {
        Ambush => arc_and_arrow_anchors_from_clicks(clicks),
        Turn | TacticalTurn => {
            if clicks.len() < 3 {
                return None;
            }
            let frame = bow_from_anchors(clicks)?;
            Some(anchors_for_bow(
                frame.center,
                frame.size,
                to_degrees(frame.angle),
                frame.bend.unwrap_or(0.0),
            ))
        }
        Envelopment => {
            if clicks.len() < 3 {
                return None;
            }
            let frame = run_and_arc_from_anchors(clicks)?;
            Some(anchors_for_run_and_arc(
                frame.center,
                frame.size,
                frame.radius?,
                to_degrees(frame.angle),
                frame.side,
            ))
        }
        Pursuit => hook_anchors_from_clicks(clicks),
        Exploitation => {
            if clicks.len() < 3 {
                return None;
            }
            let anchors = exploitation_anchors(clicks, 0.0)?;
            Some(vec![anchors.tip, anchors.end, anchors.tail])
        }
        Demonstration | ReliefInPlace => hairpin_anchors(clicks),
        Cover | Guard | Screen => security_operation_anchors(clicks),
        Block | TacticalBlock => {
            let &[top, bottom, click, ..] = clicks else {
                return None;
            };
            let bar = turf::bearing(top, bottom);
            let middle = turf::midpoint(top, bottom);
            let offset = across(middle, click, bar);
            (offset != 0.0).then(|| vec![top, bottom, step_across(middle, offset, bar)])
        }
        Disrupt | TacticalDisrupt => {
            let &[first, second, click, ..] = clicks else {
                return None;
            };
            let bar = turf::bearing(first, second);
            let offset = across(second, click, bar);
            (offset != 0.0).then(|| vec![first, second, step_across(second, offset, bar)])
        }
        Delay
        | Retirement
        | Withdraw
        | WithdrawUnderPressure
        | Disengage
        | ForwardPassageOfLines
        | RearwardPassageOfLines
        | MobileDefense => {
            let &[tip, join, click, ..] = clicks else {
                return None;
            };
            let axis = turf::bearing(join, tip);
            let offset = across(join, click, axis);
            (offset != 0.0).then(|| vec![tip, join, step_across(join, offset, axis)])
        }
        RoadblockCompleteExecuted => {
            side_anchors(clicks).map(|squared| clamp_roadblock_base(&squared))
        }
        ExplosivesPlannedStateOfReadiness
        | ExplosivesStateOfReadiness1Safe
        | ExplosivesStateOfReadiness2ArmedButPassable
        | InfiltrationLane
        | Breach
        | Bypass
        | Canalize
        | Clear
        | Penetration
        | ObstacleBypassEasy
        | ObstacleBypassDifficult
        | ObstacleBypassImpossible => side_anchors(clicks),
        AttackByFire => fire_position_anchors(clicks),
        SupportByFire => support_by_fire_anchors(clicks),
        Bridge | Gap | AssaultCrossing => parallel_rail_anchors(clicks, 4, None),
        FordEasy | FordDifficult => parallel_rail_anchors(clicks, 3, None),
        _ => None,
    }
}

fn side_anchors(clicks: &[P]) -> Option<Line> {
    let &[start, end, click, ..] = clicks else {
        return None;
    };
    let axis = turf::bearing(start, end);
    let span = turf::distance(start, end);
    if !span.is_finite() || span <= 0.0 {
        return None;
    }
    let middle = turf::destination(start, span / 2.0, axis);
    let offset = across(middle, click, axis);
    (offset != 0.0).then(|| vec![start, end, step_across(middle, offset, axis)])
}
