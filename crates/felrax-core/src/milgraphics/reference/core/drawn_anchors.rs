use crate::milgraphics::reference::core::anchors::{
    anchors_for_bow, anchors_for_run_and_arc, bow_from_anchors, run_and_arc_from_anchors,
    to_degrees,
};
use crate::milgraphics::reference::core::js::sign_or;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Line, P};
use std::f64::consts::SQRT_2;

pub const TURN_ARC_BEND: f64 = 2.0 * (SQRT_2 - 1.0);
pub const ENVELOPMENT_DEFAULT_BEND: f64 = 0.45;
const ENVELOPMENT_MIN_BEND: f64 = 0.12;
const ENVELOPMENT_MAX_BEND: f64 = 1.2;

pub fn clamp_turn_bend(bend: f64) -> f64 {
    if bend < 0.0 {
        -TURN_ARC_BEND
    } else {
        TURN_ARC_BEND
    }
}

pub fn clamp_envelopment_bend(bend: f64) -> f64 {
    let magnitude = bend.abs().clamp(ENVELOPMENT_MIN_BEND, ENVELOPMENT_MAX_BEND);
    if bend < 0.0 { -magnitude } else { magnitude }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnFrame {
    pub center: P,
    pub size: f64,
    pub rotation: f64,
    pub bend: Option<f64>,
}

pub fn drawn_anchor_frame(name: Name, coords: &[P]) -> Option<DrawnFrame> {
    match name {
        Name::Turn | Name::TacticalTurn => {
            let frame = bow_from_anchors(coords)?;
            Some(DrawnFrame {
                center: frame.center,
                size: frame.size,
                rotation: to_degrees(frame.angle),
                bend: frame.bend.map(clamp_turn_bend),
            })
        }
        Name::Envelopment => {
            let frame = run_and_arc_from_anchors(coords)?;
            Some(DrawnFrame {
                center: frame.center,
                size: frame.size,
                rotation: to_degrees(frame.angle),
                bend: frame
                    .radius
                    .filter(|_| frame.size > 0.0)
                    .map(|radius| clamp_envelopment_bend((radius / frame.size) * frame.side)),
            })
        }
        _ => None,
    }
}

pub fn drawn_anchors(name: Name, frame: &DrawnFrame) -> Option<Line> {
    if frame.size.is_nan() || frame.size <= 0.0 {
        return None;
    }
    match name {
        Name::Turn | Name::TacticalTurn => Some(anchors_for_bow(
            frame.center,
            frame.size,
            frame.rotation,
            clamp_turn_bend(frame.bend.unwrap_or(TURN_ARC_BEND)),
        )),
        Name::Envelopment => {
            let bend = clamp_envelopment_bend(frame.bend.unwrap_or(ENVELOPMENT_DEFAULT_BEND));
            Some(anchors_for_run_and_arc(
                frame.center,
                frame.size,
                bend.abs() * frame.size,
                frame.rotation,
                sign_or(bend, 1.0),
            ))
        }
        _ => None,
    }
}
