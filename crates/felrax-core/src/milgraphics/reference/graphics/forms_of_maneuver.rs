use crate::milgraphics::reference::core::anchors::{
    Frame, Hook, arc_and_arrow_anchors_from_clicks, arc_and_arrow_from_anchors, hairpin_anchors,
    hook_anchors_from_clicks, hook_from_anchors, polar, run_and_arc_from_anchors, to_degrees,
    to_radians, turn_bulges_left,
};
use crate::milgraphics::reference::core::drawn_anchors::{
    ENVELOPMENT_DEFAULT_BEND, clamp_envelopment_bend,
};
use crate::milgraphics::reference::core::geometry::{
    compute_arrowhead_points, compute_parallel_line_string, create_circular_arc, create_semicircle,
    get_perpendicular_point, label_coords_at_fraction, translate_coordinates,
};
use crate::milgraphics::reference::core::js::{sign, sign_or};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::{line_of, line_with, point_of};
use crate::milgraphics::reference::graphics::explosives_readiness::half_width_from_side;
use crate::milgraphics::reference::graphics::movement::{
    Centerline, arrow_centerline, run_label_points, solid_arrow,
};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::lerp;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options, P};
use std::f64::consts::{FRAC_PI_2, PI};

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let lines = match name {
        Name::MovementToContact => movement_to_contact(base, opts)?,
        Name::AdvanceToContact => advance_to_contact(&arrow_centerline(name, base, opts)?)?,
        Name::FrontalAttack => frontal_attack(&arrow_centerline(name, base, opts)?)?,
        Name::TurningMovement => turning_movement(&arrow_centerline(name, base, opts)?)?,
        Name::Pursuit => pursuit_hook(base)?.map_or_else(Vec::new, |hook| pursuit(&hook)),
        Name::Envelopment => envelopment(base, opts)?,
        Name::MobileDefense => mobile_defense(base, opts)?,
        Name::InfiltrationLane => infiltration_lane(base, opts)?,
        Name::Ambush => ambush(base)?,
        Name::ReliefInPlace => relief_in_place(base, opts)?,
        _ => return Err(CannotDraw),
    };
    Ok(Geom::MultiLineString(lines))
}

pub fn labels(name: Name, base: &Geom, opts: &Options) -> Drawn {
    match name {
        Name::MovementToContact => point_of(base).map(Geom::Point),
        Name::AdvanceToContact => {
            let centerline = arrow_centerline(name, base, opts)?;
            let mut points = run_label_points(&centerline, 0.5);
            points.extend(centerline.points);
            Ok(Geom::MultiPoint(points))
        }
        Name::FrontalAttack | Name::TurningMovement => {
            let centerline = arrow_centerline(name, base, opts)?;
            let mut points = vec![centerline.last, centerline.tip()];
            points.extend(centerline.points);
            Ok(Geom::MultiPoint(points))
        }
        Name::Pursuit => Ok(Geom::Point(pursuit_hook(base)?.map_or(
            [0.0, 0.0],
            |hook| {
                let span = turf::distance(hook.start, hook.join);
                let bearing = turf::bearing(hook.start, hook.join);
                turf::destination(hook.start, span / 2.0, bearing)
            },
        ))),
        Name::Envelopment => {
            let (start, end) = envelopment_run(&envelopment_frame(base, opts)?.0);
            Ok(Geom::MultiPoint(vec![start, end]))
        }
        Name::MobileDefense => mobile_defense_labels(base, opts),
        Name::InfiltrationLane => infiltration_lane_labels(base, opts),
        Name::Ambush => Ok(Geom::Point(
            ambush_frame(base)?.map_or([0.0, 0.0], |frame| frame.center),
        )),
        Name::ReliefInPlace => line_with(base, 1).map(|line| Geom::Point(line[0])),
        _ => Err(CannotDraw),
    }
}

const CONTACT_ZIG_START: f64 = 0.5;
const CONTACT_ZIG_DEG: f64 = 25.0;

fn movement_to_contact(base: &Geom, opts: &Options) -> Drawn<Vec<Line>> {
    let center = point_of(base)?;
    let r = opts.size.ok_or(CannotDraw)?.max(1.0);
    let rotation = to_radians(opts.rotation);
    let local = |x: f64, y: f64| polar(center, rotation, x, y);
    let shoulder = 0.30 * r;
    let (body, fin, wing) = (0.30 * r, 0.50 * r, 0.55 * r);
    let segment = 0.475 * r;
    let angle = to_radians(CONTACT_ZIG_DEG);
    let side_arrow = |side: f64| {
        let wing = side * wing;
        let x = shoulder + CONTACT_ZIG_START * (r - shoulder);
        let y = wing + CONTACT_ZIG_START * (0.0 - wing);
        let (dx, dy) = (segment * angle.cos(), side * (segment * angle.sin()));
        let line = vec![
            local(x, y),
            local(x + dx, y + dy),
            local(x + dx / 2.0, y + dy),
            local(x + 3.0 * dx / 2.0, y + 2.0 * dy),
        ];
        let head = compute_arrowhead_points(line[2], line[3], 0.08 * r, 35.0);
        [line, head]
    };
    let mut lines = vec![
        vec![
            local(r, 0.0),
            local(shoulder, wing),
            local(shoulder, body),
            local(-r, fin),
        ],
        vec![
            local(-r, -fin),
            local(shoulder, -body),
            local(shoulder, -wing),
            local(r, 0.0),
        ],
    ];
    lines.extend(side_arrow(1.0));
    lines.extend(side_arrow(-1.0));
    Ok(lines)
}

const ZIG_START_T: f64 = 0.5;
const ZIG_SEG_PER_FLANK: f64 = 1.16;
const ZIG_HEAD_PER_FLANK: f64 = 0.2;
const ZIG_ANGLE_DEG: f64 = 37.0;
const ZIG_GAP_PER_FLANK: f64 = 0.135;

fn zigzag(wing: P, tip: P, center_end: P, heading: f64) -> [Line; 2] {
    let outward = turf::bearing(center_end, wing);
    let turn = sign((((outward - heading) % 360.0) + 540.0) % 360.0 - 180.0);
    let flank = turf::distance(wing, tip);
    let flank_bearing = turf::bearing(wing, tip);
    let start = turf::destination(
        turf::destination(wing, flank * ZIG_START_T, flank_bearing),
        flank * ZIG_GAP_PER_FLANK,
        flank_bearing + turn * 90.0,
    );
    let step = flank * ZIG_SEG_PER_FLANK;
    let stroke = heading + turn * ZIG_ANGLE_DEG;
    let back = (step * to_radians(ZIG_ANGLE_DEG).cos()) / 2.0;
    let first = turf::destination(start, step, stroke);
    let second = turf::destination(first, back, heading + 180.0);
    let third = turf::destination(second, step, stroke);
    let mut head = compute_arrowhead_points(second, third, flank * ZIG_HEAD_PER_FLANK, 35.0);
    head.push(head[0]);
    [vec![start, first, second, third], head]
}

fn advance_to_contact(centerline: &Centerline) -> Drawn<Vec<Line>> {
    let mut lines = solid_arrow(centerline)?;
    let (left_wing, tip, right_wing) = (lines[1][1], lines[1][2], lines[1][3]);
    let heading = turf::bearing(centerline.last, tip);
    lines.extend(zigzag(left_wing, tip, centerline.last, heading));
    lines.extend(zigzag(right_wing, tip, centerline.last, heading));
    Ok(lines)
}

const FRONTAL_ATTACK_BAR_HALF: f64 = 4.0;
const TURNING_MOVEMENT_LINE_AT: f64 = 0.35;
const TURNING_MOVEMENT_LINE_HALF: f64 = 3.0;

fn bar_across(at: P, beside: P, half: f64) -> Line {
    vec![
        get_perpendicular_point(at, beside, half),
        get_perpendicular_point(at, beside, -half),
    ]
}

fn frontal_attack(centerline: &Centerline) -> Drawn<Vec<Line>> {
    let mut lines = solid_arrow(centerline)?;
    lines.push(bar_across(
        centerline.tip(),
        centerline.last,
        FRONTAL_ATTACK_BAR_HALF * centerline.radius,
    ));
    Ok(lines)
}

fn turning_movement(centerline: &Centerline) -> Drawn<Vec<Line>> {
    let mut lines = solid_arrow(centerline)?;
    let (start, next) = (centerline.points[0], centerline.points[1]);
    lines.push(bar_across(
        lerp(start, next, TURNING_MOVEMENT_LINE_AT),
        next,
        TURNING_MOVEMENT_LINE_HALF * centerline.radius,
    ));
    Ok(lines)
}

const PURSUIT_ARROW_DEG: f64 = 30.0;
const PURSUIT_ARROW_RATIO: f64 = 0.25;
const PURSUIT_CROSSBAR_OVERHANG: f64 = 1.3;
const PURSUIT_ARC_STEPS: usize = 48;

fn pursuit_hook(base: &Geom) -> Drawn<Option<Hook>> {
    Ok(hook_anchors_from_clicks(line_of(base)?).and_then(|anchors| hook_from_anchors(&anchors)))
}

fn pursuit(hook: &Hook) -> Vec<Line> {
    let arc: Line = (0..=PURSUIT_ARC_STEPS)
        .map(|i| {
            let angle = hook.start_angle + (hook.sweep * PI * i as f64) / PURSUIT_ARC_STEPS as f64;
            translate_coordinates(hook.center, hook.radius, angle)
        })
        .collect();
    let (approach, tip) = (arc[PURSUIT_ARC_STEPS - 1], arc[PURSUIT_ARC_STEPS]);
    let arrow = hook.radius * PURSUIT_ARROW_RATIO;
    let head = compute_arrowhead_points(approach, tip, arrow, PURSUIT_ARROW_DEG);
    let cross_half = arrow * to_radians(PURSUIT_ARROW_DEG).sin() * PURSUIT_CROSSBAR_OVERHANG;
    let heading = to_radians(90.0 - turf::bearing(approach, tip));
    let crossbar = vec![
        translate_coordinates(tip, cross_half, heading + FRAC_PI_2),
        translate_coordinates(tip, cross_half, heading - FRAC_PI_2),
    ];
    vec![vec![hook.start, hook.join], arc, head, crossbar]
}

const ENVELOPMENT_HEAD_RATIO: f64 = 0.3;
const ENVELOPMENT_HEAD_MAX_OF_RADIUS: f64 = 0.8;
const ENVELOPMENT_ARC_STEPS: usize = 48;

fn envelopment_frame(base: &Geom, opts: &Options) -> Drawn<(Frame, f64)> {
    let mut frame = run_and_arc_from_anchors(line_of(base)?).ok_or(CannotDraw)?;
    let radius = frame.radius.unwrap_or_else(|| {
        let bend = clamp_envelopment_bend(opts.bend.unwrap_or(ENVELOPMENT_DEFAULT_BEND));
        frame.side = sign_or(bend, 1.0);
        bend.abs() * frame.size
    });
    Ok((frame, radius))
}

fn envelopment_run(frame: &Frame) -> (P, P) {
    let at = |u: f64| polar(frame.center, frame.angle, u, 0.0);
    (at(-frame.size), at(frame.size))
}

fn envelopment(base: &Geom, opts: &Options) -> Drawn<Vec<Line>> {
    let (frame, radius) = envelopment_frame(base, opts)?;
    let (start, end) = envelopment_run(&frame);
    let arc: Line = (0..=ENVELOPMENT_ARC_STEPS)
        .map(|i| {
            let phi = PI * (1.0 - i as f64 / ENVELOPMENT_ARC_STEPS as f64);
            polar(
                frame.center,
                frame.angle,
                frame.size + radius + radius * (frame.side * phi).cos(),
                radius * (frame.side * phi).sin(),
            )
        })
        .collect();
    let asked = opts
        .head_size
        .unwrap_or(opts.size.unwrap_or(1.0) * ENVELOPMENT_HEAD_RATIO);
    let head_size = if radius > 0.0 {
        asked.min(radius * ENVELOPMENT_HEAD_MAX_OF_RADIUS)
    } else {
        asked
    };
    let head = compute_arrowhead_points(
        arc[ENVELOPMENT_ARC_STEPS - 1],
        arc[ENVELOPMENT_ARC_STEPS],
        head_size,
        45.0,
    );
    Ok(vec![vec![start, end], arc, head])
}

const MD_BARB_BASE_OF_RADIUS: f64 = 0.52;
const MD_BARB_ALONG_LINE: f64 = 0.27;
const MD_BARB_ALONG_ARC: f64 = 0.15;
const MD_ARC_STEPS: usize = 36;
const MD_LABEL_REACH_OF_RADIUS: f64 = 0.7;
const MD_LEGACY_DIAMETER_SHARE: f64 = 0.5;

struct Hairpin {
    tip: P,
    join: P,
    far: P,
    center: P,
    radius: f64,
    axis: f64,
    length: f64,
    side: f64,
}

fn mobile_defense_frame(coords: &[P], opts: &Options) -> Drawn<Hairpin> {
    let &[.., join, tip] = coords else {
        return Err(CannotDraw);
    };
    let length = turf::distance(join, tip).max(1.0);
    let axis = turf::bearing(join, tip);
    let (diameter, side) = if coords.len() >= 3 {
        let reach = turf::distance(join, coords[0]);
        let toward = turf::bearing(join, coords[0]);
        let across = reach * (((toward - axis) * PI) / 180.0).sin();
        (across.abs().max(1.0), sign_or(across, 1.0))
    } else {
        let mirrored = opts.mirrored.unwrap_or(false);
        (
            (length * MD_LEGACY_DIAMETER_SHARE).max(1.0),
            if mirrored { -1.0 } else { 1.0 },
        )
    };
    let radius = diameter / 2.0;
    let across_bearing = axis + side * 90.0;
    Ok(Hairpin {
        tip,
        join,
        far: turf::destination(join, diameter, across_bearing),
        center: turf::destination(join, radius, across_bearing),
        radius,
        axis,
        length,
        side,
    })
}

fn point_along_path(path: &[P], target: f64) -> P {
    if path.len() == 1 || target <= 0.0 {
        return path[0];
    }
    let mut travelled = 0.0;
    for pair in path.windows(2) {
        let step = turf::distance(pair[0], pair[1]);
        if travelled + step >= target {
            let t = if step > 0.0 {
                (target - travelled) / step
            } else {
                0.0
            };
            return lerp(pair[0], pair[1], t);
        }
        travelled += step;
    }
    path[path.len() - 1]
}

fn barb_on(path: &[P], along: f64, base: f64, outward: impl Fn(P) -> f64) -> Line {
    let mut half = base / 2.0;
    let ends = |half: f64| {
        (
            point_along_path(path, along - half),
            point_along_path(path, along + half),
        )
    };
    let (mut b1, mut b2) = ends(half);
    for _ in 0..2 {
        let chord = turf::distance(b1, b2);
        if chord.is_nan() || chord <= 0.0 {
            break;
        }
        half *= base / chord;
        (b1, b2) = ends(half);
    }
    let middle = turf::midpoint(b1, b2);
    let base_bearing = turf::bearing(b1, b2);
    let turned = if (outward(middle) - base_bearing + 360.0) % 360.0 < 180.0 {
        90.0
    } else {
        -90.0
    };
    let height = base * (3.0_f64.sqrt() / 2.0);
    let apex = turf::destination(middle, height, base_bearing + turned);
    vec![b1, apex, b2, b1]
}

fn mobile_defense(base: &Geom, opts: &Options) -> Drawn<Vec<Line>> {
    let coords = line_of(base)?;
    if coords.len() < 2 {
        return Ok(Vec::new());
    }
    let Hairpin {
        tip,
        join,
        far,
        center,
        radius,
        axis,
        length,
        side,
    } = mobile_defense_frame(coords, opts)?;
    let start_bearing = axis - side * 90.0;
    let arc: Line = (0..=MD_ARC_STEPS)
        .map(|i| {
            let bearing = start_bearing - side * 180.0 * (i as f64 / MD_ARC_STEPS as f64);
            turf::destination(center, radius, bearing)
        })
        .collect();
    let near_line = vec![join, tip];
    let far_line = vec![far, turf::destination(far, length, axis)];
    let barb = (radius * MD_BARB_BASE_OF_RADIUS).max(1.0);
    let along_line = length * (1.0 - MD_BARB_ALONG_LINE);
    let arc_barb = |t: f64| {
        barb_on(&arc, PI * radius * t, barb, |middle| {
            turf::bearing(center, middle)
        })
    };
    let barbs = [
        barb_on(&near_line, along_line, barb, |_| axis - side * 90.0),
        barb_on(&far_line, along_line, barb, |_| axis + side * 90.0),
        arc_barb(MD_BARB_ALONG_ARC),
        arc_barb(1.0 - MD_BARB_ALONG_ARC),
    ];
    let head = compute_arrowhead_points(join, tip, barb, 45.0);
    let mut lines = vec![near_line, arc, far_line, head];
    lines.extend(barbs);
    Ok(lines)
}

fn mobile_defense_labels(base: &Geom, opts: &Options) -> Drawn {
    let coords = line_of(base)?;
    if coords.len() < 2 {
        return Ok(Geom::MultiPoint(coords.to_vec()));
    }
    let frame = mobile_defense_frame(coords, opts)?;
    let at = turf::destination(
        frame.center,
        frame.radius * MD_LABEL_REACH_OF_RADIUS,
        frame.axis + 180.0,
    );
    Ok(Geom::MultiPoint(vec![at, frame.tip]))
}

fn infiltration_lane(base: &Geom, opts: &Options) -> Drawn<Vec<Line>> {
    let coords = line_of(base)?;
    if coords.len() < 2 {
        return Ok(Vec::new());
    }
    let half = half_width_from_side(coords, opts.radius);
    Ok(vec![
        compute_parallel_line_string(&coords[..2], half)?,
        compute_parallel_line_string(&coords[..2], -half)?,
    ])
}

fn infiltration_lane_labels(base: &Geom, opts: &Options) -> Drawn {
    let coords = line_with(base, 1)?;
    let points = match coords {
        &[start, end, ..] => {
            label_coords_at_fraction(start, end, 0.5, half_width_from_side(coords, opts.radius))
        }
        _ => vec![coords[0], coords[0]],
    };
    Ok(Geom::MultiPoint(points))
}

const AMBUSH_HASHES: usize = 7;
const AMBUSH_ARROW_HASH: usize = 4;

struct AmbushFrame {
    center: P,
    angle: f64,
    radius: f64,
    reach: f64,
}

fn ambush_frame(base: &Geom) -> Drawn<Option<AmbushFrame>> {
    let drawn = arc_and_arrow_anchors_from_clicks(line_of(base)?)
        .and_then(|anchors| arc_and_arrow_from_anchors(&anchors));
    Ok(drawn.map(|drawn| AmbushFrame {
        center: drawn.center,
        angle: drawn.angle,
        radius: drawn.radius,
        reach: drawn.arrow_reach,
    }))
}

fn ambush(base: &Geom) -> Drawn<Vec<Line>> {
    let Some(AmbushFrame {
        center,
        angle,
        radius,
        reach,
    }) = ambush_frame(base)?
    else {
        return Ok(Vec::new());
    };
    let at = |x: f64, y: f64| polar(center, angle, x, y);
    let y_max = radius * to_radians(60.0).sin();
    let chord_x = 0.5 * radius;
    let mut lines = vec![create_circular_arc(
        center,
        to_degrees(angle),
        radius,
        -60.0,
        60.0,
        48,
    )];
    for i in (1..=AMBUSH_HASHES).filter(|&i| i != AMBUSH_ARROW_HASH) {
        let y = -y_max + (i as f64 * (2.0 * y_max)) / 8.0;
        let arc_x = (radius * radius - y * y).max(0.0).sqrt();
        lines.push(vec![at(chord_x, y), at(arc_x, y)]);
    }
    let (rear, tip) = (at(chord_x, 0.0), at(reach * radius, 0.0));
    lines.push(vec![rear, tip]);
    lines.push(compute_arrowhead_points(rear, tip, radius * 0.25, 30.0));
    Ok(lines)
}

const RELIEF_HEAD_LEG_SHARE: f64 = 0.2;
const RELIEF_CURVE_STEPS: usize = 32;

fn relief_points(coords: &[P], opts: &Options) -> Drawn<[P; 4]> {
    if let Some(&[p1, p2, p3, p4]) = hairpin_anchors(coords).as_deref() {
        return Ok([p1, p2, p3, p4]);
    }
    if let &[p1, p2, p3, p4, ..] = coords {
        return Ok([p1, p2, p3, p4]);
    }
    let &[p1, .., p2] = coords else {
        return Err(CannotDraw);
    };
    let height = opts.size.unwrap_or(20.0).max(1.0) * 3.0;
    let preview = turf::destination(p2, height, turf::bearing(p1, p2) + 90.0);
    match hairpin_anchors(&[p1, p2, preview]).as_deref() {
        Some(&[p1, p2, p3, p4]) => Ok([p1, p2, p3, p4]),
        _ => Ok([p1, p2, preview, p1]),
    }
}

fn relief_in_place(base: &Geom, opts: &Options) -> Drawn<Vec<Line>> {
    let [p1, p2, p3, p4] = relief_points(line_of(base)?, opts)?;
    let curve = create_semicircle(
        p2,
        p3,
        turf::bearing(p2, p3),
        turf::distance(p2, p3) / 2.0,
        RELIEF_CURVE_STEPS,
        turn_bulges_left(p1, p2, p3),
    )?;
    let head = |from: P, tip: P| {
        compute_arrowhead_points(
            from,
            tip,
            turf::distance(from, tip) * RELIEF_HEAD_LEG_SHARE,
            45.0,
        )
    };
    Ok(vec![
        vec![p4, p3],
        curve,
        vec![p2, p1],
        head(p2, p1),
        head(p4, p3),
    ])
}
