use crate::milgraphics::reference::core::js::{hypot, sign, sign_or};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::types::{Line, P};
use std::f64::consts::PI;

const MIN_SIZE: f64 = 1.0;
const ARC_HALF_SPAN_DEG: f64 = 60.0;
pub const ARC_ARROW_DEFAULT_REACH: f64 = 2.0;
pub const ARC_ARROW_MIN_REACH: f64 = 1.25;
pub const PARALLEL_LEGS_HALF_OPENING: f64 = 0.35;

pub fn to_radians(degrees: f64) -> f64 {
    (degrees * PI) / 180.0
}

pub fn to_degrees(radians: f64) -> f64 {
    (radians * 180.0) / PI
}

pub fn planar_angle(a: P, b: P) -> f64 {
    to_radians(90.0 - turf::bearing(a, b))
}

pub fn polar(center: P, angle: f64, u: f64, v: f64) -> P {
    let distance = hypot(u, v);
    if distance == 0.0 {
        return center;
    }
    turf::destination(center, distance, 90.0 - to_degrees(angle + v.atan2(u)))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub center: P,
    pub angle: f64,
    pub size: f64,
    pub side: f64,
    pub radius: Option<f64>,
    pub bend: Option<f64>,
}

fn axis_frame(start: P, end: P) -> Option<Frame> {
    let span = turf::distance(start, end);
    if !span.is_finite() || span < MIN_SIZE {
        return None;
    }
    let center = turf::destination(start, span / 2.0, turf::bearing(start, end));
    Some(Frame {
        center,
        angle: planar_angle(center, end),
        size: span / 2.0,
        side: 1.0,
        radius: None,
        bend: None,
    })
}

pub fn local_of(center: P, angle: f64, p: P) -> (f64, f64) {
    let distance = turf::distance(center, p);
    if distance == 0.0 {
        return (0.0, 0.0);
    }
    let delta = planar_angle(center, p) - angle;
    (distance * delta.cos(), distance * delta.sin())
}

pub fn frame_from_anchors(coords: &[P]) -> Option<Frame> {
    if coords.len() < 2 {
        return None;
    }
    let mut frame = axis_frame(coords[0], coords[coords.len() - 1])?;
    if coords.len() >= 3 {
        let (_, v) = local_of(frame.center, frame.angle, coords[coords.len() - 2]);
        frame.side = sign_or(v, 1.0);
    }
    Some(frame)
}

pub fn run_and_arc_from_anchors(coords: &[P]) -> Option<Frame> {
    if coords.len() < 2 {
        return None;
    }
    let mut frame = axis_frame(coords[0], coords[1])?;
    if let Some(&foot) = coords.get(2) {
        let (u, v) = local_of(frame.center, frame.angle, foot);
        let diameter = u - frame.size;
        if diameter > 0.0 {
            frame.radius = Some(diameter / 2.0);
        }
        if v != 0.0 {
            frame.side = sign(v);
        }
    }
    if let Some(&orient) = coords.get(3) {
        let (_, v) = local_of(frame.center, frame.angle, orient);
        if v != 0.0 {
            frame.side = sign(v);
        }
    }
    Some(frame)
}

pub fn anchors_for_run_and_arc(
    center: P,
    size: f64,
    radius: f64,
    rotation: f64,
    side: f64,
) -> Line {
    let angle = to_radians(rotation);
    let flank = sign_or(side, 1.0);
    vec![
        polar(center, angle, -size, 0.0),
        polar(center, angle, size, 0.0),
        polar(center, angle, size + 2.0 * radius, 0.0),
        polar(center, angle, size + radius, flank * radius),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hook {
    pub start: P,
    pub join: P,
    pub tip: P,
    pub center: P,
    pub radius: f64,
    pub start_angle: f64,
    pub sweep: f64,
}

pub fn hook_from_anchors(coords: &[P]) -> Option<Hook> {
    let &[start, join, tip, ..] = coords else {
        return None;
    };
    let diameter = turf::distance(join, tip);
    if !diameter.is_finite() || diameter < MIN_SIZE {
        return None;
    }
    let radius = diameter / 2.0;
    let center = turf::destination(join, radius, turf::bearing(join, tip));
    let start_angle = planar_angle(center, join);
    let apex = |sweep: f64| {
        turf::destination(
            center,
            radius,
            90.0 - to_degrees(start_angle + (sweep * PI) / 2.0),
        )
    };
    let sweep = if turf::distance(start, apex(1.0)) >= turf::distance(start, apex(-1.0)) {
        1.0
    } else {
        -1.0
    };
    Some(Hook {
        start,
        join,
        tip,
        center,
        radius,
        start_angle,
        sweep,
    })
}

pub fn bow_from_anchors(coords: &[P]) -> Option<Frame> {
    let &[tip, rear, ..] = coords else {
        return None;
    };
    let mut frame = axis_frame(rear, tip)?;
    if let Some(&bow) = coords.get(2) {
        let (_, v) = local_of(frame.center, frame.angle, bow);
        if frame.size > 0.0 {
            frame.bend = Some((-2.0 * v) / frame.size);
        }
    }
    Some(frame)
}

pub fn anchors_for_bow(center: P, size: f64, rotation: f64, bend: f64) -> Line {
    let angle = to_radians(rotation);
    vec![
        polar(center, angle, size, 0.0),
        polar(center, angle, -size, 0.0),
        polar(center, angle, 0.0, (-bend * size) / 2.0),
    ]
}

pub fn square_onto_bisector(tip: P, one: P, two: P) -> Option<P> {
    let middle = turf::midpoint(one, two);
    let back = turf::bearing(one, two);
    let reach = turf::distance(middle, tip);
    if !reach.is_finite() || reach <= 0.0 {
        return None;
    }
    let turn = ((turf::bearing(middle, tip) - back) * PI) / 180.0;
    let across = reach * turn.sin();
    if !across.is_finite() || across == 0.0 {
        return None;
    }
    if (reach * turn.cos()).abs() < reach * 1e-3 {
        return Some(tip);
    }
    Some(turf::destination(
        middle,
        across.abs(),
        back + sign(across) * 90.0,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcArrow {
    pub center: P,
    pub angle: f64,
    pub radius: f64,
    pub arrow_reach: f64,
}

pub fn arc_and_arrow_from_anchors(coords: &[P]) -> Option<ArcArrow> {
    let &[tip, upper, lower, ..] = coords else {
        return None;
    };
    let chord = turf::distance(upper, lower);
    if !chord.is_finite() || chord < MIN_SIZE {
        return None;
    }
    let chord_mid = turf::destination(upper, chord / 2.0, turf::bearing(upper, lower));
    let outward = turf::bearing(chord_mid, tip) + 180.0;
    let at = |distance: f64| turf::destination(chord_mid, distance, outward);
    let miss = |distance: f64| {
        let center = at(distance);
        let delta = to_degrees(planar_angle(center, upper) - planar_angle(center, tip));
        (((delta % 360.0) + 540.0) % 360.0) - 180.0 - ARC_HALF_SPAN_DEG
    };
    let mut low = 0.0;
    let mut high = (4.0 * (chord / 2.0)).max(MIN_SIZE);
    while miss(high) > 0.0 && high < 1e9 {
        high *= 2.0;
    }
    for _ in 0..80 {
        let mid = (low + high) / 2.0;
        if miss(mid) > 0.0 {
            low = mid;
        } else {
            high = mid;
        }
    }
    let center = at((low + high) / 2.0);
    let radius = turf::distance(center, upper);
    Some(ArcArrow {
        center,
        angle: planar_angle(center, tip),
        radius,
        arrow_reach: if radius > 0.0 {
            turf::distance(center, tip) / radius
        } else {
            ARC_ARROW_DEFAULT_REACH
        },
    })
}

pub fn anchors_for_arc_and_arrow(center: P, radius: f64, rotation: f64, reach: f64) -> Line {
    let angle = to_radians(rotation);
    let at = |distance: f64, planar: f64| {
        turf::destination(
            center,
            distance,
            90.0 - to_degrees(angle + to_radians(planar)),
        )
    };
    vec![
        at(reach * radius, 0.0),
        at(radius, ARC_HALF_SPAN_DEG),
        at(radius, -ARC_HALF_SPAN_DEG),
    ]
}

pub fn arc_and_arrow_anchors_from_clicks(clicks: &[P]) -> Option<Line> {
    if clicks.len() >= 3 {
        let frame = arc_and_arrow_from_anchors(&clicks[..3])?;
        return Some(anchors_for_arc_and_arrow(
            frame.center,
            frame.radius,
            to_degrees(frame.angle),
            frame.arrow_reach.max(ARC_ARROW_MIN_REACH),
        ));
    }
    let &[tip, click] = clicks else {
        return None;
    };
    let reach = ARC_ARROW_DEFAULT_REACH;
    let span = turf::distance(tip, click);
    if !span.is_finite() || span <= 0.0 {
        return None;
    }
    let half = to_radians(ARC_HALF_SPAN_DEG);
    let radius = span / (reach * reach + 1.0 - 2.0 * reach * half.cos()).sqrt();
    if radius.is_nan() || radius <= 0.0 {
        return None;
    }
    let offset = to_degrees(((radius * half.sin()) / span).min(1.0).asin());
    let to_click = turf::bearing(tip, click);
    let candidate = |sign: f64| {
        let center = turf::destination(tip, reach * radius, to_click + sign * offset);
        anchors_for_arc_and_arrow(center, radius, 90.0 - turf::bearing(center, tip), reach)
    };
    let (plus, minus) = (candidate(1.0), candidate(-1.0));
    if turf::distance(plus[1], click) <= turf::distance(minus[1], click) {
        Some(plus)
    } else {
        Some(minus)
    }
}

pub fn anchors_for_parallel_legs(tip: P, size: f64, rotation: f64, opening_share: f64) -> Line {
    let angle = to_radians(rotation);
    let opening = 2.0 * size * opening_share;
    vec![
        tip,
        polar(tip, angle, size, 0.0),
        polar(tip, angle, size, opening),
        polar(tip, angle, 0.0, opening),
    ]
}

pub fn parallel_legs_from_anchors(coords: &[P]) -> Option<(P, f64, f64)> {
    let &[tip, bend, ..] = coords else {
        return None;
    };
    let size = turf::distance(tip, bend);
    (size > 0.0).then(|| (tip, size, planar_angle(tip, bend)))
}

pub fn hairpin_fourth_point(p1: P, p2: P, p3: P) -> P {
    let reach = turf::distance(p2, p1);
    if reach > 0.0 {
        turf::destination(p3, reach, turf::bearing(p2, p1))
    } else {
        p3
    }
}

pub fn support_by_fire_anchors(clicks: &[P]) -> Option<Line> {
    if clicks.len() >= 4 {
        return Some(clicks[..4].to_vec());
    }
    let &[one, two, ref rest @ ..] = clicks else {
        return None;
    };
    let back = turf::distance(one, two);
    if back.is_nan() || back <= 0.0 {
        return None;
    }
    if let Some(&three) = rest.first() {
        return Some(vec![one, two, three, hairpin_fourth_point(three, one, two)]);
    }
    let forward = turf::bearing(one, two) - 90.0;
    let reach = back * (2.0 / 3.0);
    Some(vec![
        one,
        two,
        turf::destination(one, reach, forward),
        turf::destination(two, reach, forward),
    ])
}

pub fn across(from: P, at: P, axis: f64) -> f64 {
    let reach = turf::distance(from, at);
    if !reach.is_finite() || reach <= 0.0 {
        return 0.0;
    }
    let across = reach * (((turf::bearing(from, at) - axis) * PI) / 180.0).sin();
    if across.is_finite() { across } else { 0.0 }
}

pub fn step_across(from: P, across: f64, axis: f64) -> P {
    turf::destination(from, across.abs(), axis + sign(across) * 90.0)
}

pub fn hairpin_anchors(points: &[P]) -> Option<Line> {
    let &[p1, p2, click, ..] = points else {
        return None;
    };
    let axis = turf::bearing(p2, p1);
    let reach = turf::distance(p2, click);
    if reach.is_nan() || reach <= 0.0 {
        return None;
    }
    let offset = across(p2, click, axis);
    let p3 = if offset != 0.0 {
        step_across(p2, offset, axis)
    } else {
        click
    };
    Some(vec![p1, p2, p3, hairpin_fourth_point(p1, p2, p3)])
}

pub fn turn_bulges_left(tip: P, bend: P, far: P) -> bool {
    ((turf::bearing(tip, bend) - turf::bearing(bend, far) + 540.0) % 360.0) - 180.0 > 0.0
}

pub fn hook_anchors_from_clicks(clicks: &[P]) -> Option<Line> {
    let &[start, join, ref rest @ ..] = clicks else {
        return None;
    };
    let run_bearing = turf::bearing(start, join);
    let Some(&click) = rest.first() else {
        let run = turf::distance(start, join);
        if !run.is_finite() || run <= 0.0 {
            return None;
        }
        return Some(vec![
            start,
            join,
            turf::destination(join, run * 0.25, run_bearing + 90.0),
        ]);
    };
    let offset = across(join, click, run_bearing);
    (offset != 0.0).then(|| vec![start, join, step_across(join, offset, run_bearing)])
}

fn far_point_beside_two(coords: &[P]) -> P {
    if coords.len() < 4 {
        return coords[2];
    }
    let two = coords[1];
    if turf::distance(two, coords[3]) <= turf::distance(two, coords[2]) {
        coords[3]
    } else {
        coords[2]
    }
}

pub fn parallel_rail_anchors(
    clicks: &[P],
    stored: usize,
    preview_gap: Option<f64>,
) -> Option<Line> {
    let &[one, two, ..] = clicks else {
        return None;
    };
    let along = turf::bearing(one, two);
    let bar = turf::distance(one, two);
    if !bar.is_finite() || bar <= 0.0 {
        return None;
    }
    let offset = if clicks.len() >= 3 {
        across(two, far_point_beside_two(clicks), along)
    } else {
        -preview_gap.unwrap_or(bar / 3.0)
    };
    if offset == 0.0 {
        return None;
    }
    let across_two = step_across(two, offset, along);
    if stored < 4 {
        return Some(vec![one, two, across_two]);
    }
    let across_one = turf::destination(across_two, bar, along + 180.0);
    Some(vec![one, two, across_one, across_two])
}

pub fn parallel_rail_frame(coords: &[P]) -> Option<([P; 2], f64)> {
    if coords.len() < 3 {
        return None;
    }
    let (one, two) = (coords[0], coords[1]);
    let along = turf::bearing(one, two);
    let offset = across(two, far_point_beside_two(coords), along);
    if offset == 0.0 {
        return None;
    }
    let half = offset.abs() / 2.0;
    let side = along + sign(offset) * 90.0;
    let shift = |from: P| turf::destination(from, half, side);
    Some(([shift(one), shift(two)], half))
}

pub fn rectangle_from_axis(p1: P, p2: P, half_width: f64) -> Line {
    let axis = turf::bearing(p1, p2);
    let off = |from: P, bearing: f64| {
        if half_width > 0.0 {
            turf::destination(from, half_width, bearing)
        } else {
            from
        }
    };
    let first = off(p1, axis - 90.0);
    vec![
        first,
        off(p2, axis - 90.0),
        off(p2, axis + 90.0),
        off(p1, axis + 90.0),
        first,
    ]
}
