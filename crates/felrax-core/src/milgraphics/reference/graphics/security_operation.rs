use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options, P};
use std::f64::consts::PI;

const LABEL_PADDING_PX: f64 = 50.0;
const LABEL_GAP_PX: f64 = 20.0;
const ARROW_LENGTH_PX: f64 = 75.0;
const ARROW_DEPTH_PX: f64 = 20.0;
const ARROW_HEAD_LENGTH_PX: f64 = 10.0;
const ARROW_HEAD_DEGREE: f64 = 60.0;
const CENTER_PADDING_PX: f64 = LABEL_PADDING_PX + LABEL_GAP_PX;
const ARM_PX: f64 = 3.0 * ARROW_LENGTH_PX - ARROW_DEPTH_PX - CENTER_PADDING_PX;
const ARM_PROFILE: [P; 4] = [
    [0.0, 0.0],
    [(2.0 * ARROW_LENGTH_PX - CENTER_PADDING_PX) / ARM_PX, 0.0],
    [
        (2.0 * ARROW_LENGTH_PX - ARROW_DEPTH_PX - CENTER_PADDING_PX) / ARM_PX,
        ARROW_DEPTH_PX / ARM_PX,
    ],
    [1.0, ARROW_DEPTH_PX / ARM_PX],
];
const HALF_GAP_RATIO: f64 = 0.21;
const LABEL_INSET_RATIO: f64 = 0.04;
const FOLD_DEPTH_RATIO: f64 = ARROW_DEPTH_PX / ARM_PX;
const ARROW_HEAD_RATIO: f64 = ARROW_HEAD_LENGTH_PX / ARM_PX;

fn at(from: P, bearing: f64, along: f64, across: f64) -> P {
    let forward = turf::destination(from, along, bearing);
    if across == 0.0 {
        return forward;
    }
    let turn = if across > 0.0 { -90.0 } else { 90.0 };
    turf::destination(forward, across.abs(), bearing + turn)
}

pub fn security_operation_anchors(coords: &[P]) -> Option<Line> {
    if coords.len() >= 4 {
        return Some(coords[..4].to_vec());
    }
    let &[tip, inner, ref rest @ ..] = coords else {
        return None;
    };
    let arm = turf::distance(tip, inner);
    if arm.is_nan() || arm <= 0.0 {
        return None;
    }
    if let Some(&other_inner) = rest.first() {
        let outward = turf::bearing(inner, other_inner);
        return outward
            .is_finite()
            .then(|| vec![tip, inner, other_inner, at(other_inner, outward, arm, 0.0)]);
    }
    let inward = turf::bearing(tip, inner);
    let other_inner = at(inner, inward, arm * 2.0 * HALF_GAP_RATIO, 0.0);
    Some(vec![
        tip,
        inner,
        other_inner,
        at(other_inner, inward, arm, 0.0),
    ])
}

struct Frame {
    anchors: [P; 4],
    arm: f64,
    other_arm: f64,
}

fn frame(base: &Geom) -> Drawn<Frame> {
    let anchors = security_operation_anchors(line_of(base)?).ok_or(CannotDraw)?;
    let anchors: [P; 4] = anchors.try_into().map_err(|_| CannotDraw)?;
    let arm = turf::distance(anchors[0], anchors[1]);
    let other_arm = turf::distance(anchors[2], anchors[3]);
    if arm > 0.0 && other_arm > 0.0 {
        Ok(Frame {
            anchors,
            arm,
            other_arm,
        })
    } else {
        Err(CannotDraw)
    }
}

fn folded_arm(inner: P, tip: P, mirrored: bool) -> [Line; 2] {
    let side = if mirrored { -1.0 } else { 1.0 };
    let chord = turf::distance(inner, tip);
    let fold = (FOLD_DEPTH_RATIO.atan() * 180.0) / PI;
    let bearing = turf::bearing(inner, tip) + side * fold;
    let arm = chord / (1.0 + FOLD_DEPTH_RATIO * FOLD_DEPTH_RATIO).sqrt();
    let mut line: Line = ARM_PROFILE
        .iter()
        .map(|[along, lateral]| at(inner, bearing, along * arm, side * lateral * arm))
        .collect();
    line[3] = tip;
    let back = turf::bearing(tip, line[2]);
    let barb = arm * ARROW_HEAD_RATIO;
    let head = vec![
        at(tip, back + ARROW_HEAD_DEGREE / 2.0, barb, 0.0),
        tip,
        at(tip, back - ARROW_HEAD_DEGREE / 2.0, barb, 0.0),
    ];
    [line, head]
}

pub fn security_operation_graphics(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    let Ok(Frame { anchors, .. }) = frame(base) else {
        return Ok(Geom::MultiLineString(Vec::new()));
    };
    let mut lines = folded_arm(anchors[1], anchors[0], false).to_vec();
    lines.extend(folded_arm(anchors[2], anchors[3], true));
    Ok(Geom::MultiLineString(lines))
}

pub fn security_operation_labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    let Ok(Frame {
        anchors,
        arm,
        other_arm,
    }) = frame(base)
    else {
        return Ok(Geom::MultiPoint(Vec::new()));
    };
    let centre = turf::midpoint(anchors[1], anchors[2]);
    let inset = |from: P, arm: f64| {
        at(
            from,
            turf::bearing(from, centre),
            arm * LABEL_INSET_RATIO,
            0.0,
        )
    };
    Ok(Geom::MultiPoint(vec![
        inset(anchors[1], arm),
        inset(anchors[2], other_arm),
    ]))
}
