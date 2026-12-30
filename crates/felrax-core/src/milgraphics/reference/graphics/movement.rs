use crate::milgraphics::reference::core::axis_width::{
    BY_FIRE_SHAFT, BY_FIRE_STANDOFF, tip_overhang_of,
};
use crate::milgraphics::reference::core::geometry::{
    compute_arrowhead_points, compute_parallel_line_string, create_main_attack_arrow,
    get_extended_point, get_fire_position_bracket, get_perpendicular_point,
    label_coords_at_fraction, trim_line_end,
};
use crate::milgraphics::reference::core::js::truthy_or;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::lerp;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options, P};

pub const UNSTATED_HALF_WIDTH_METERS: f64 = 20.0;
const TWIST_HALF_WIDTHS: f64 = 3.0;
const BY_FIRE_BAR_HALF: f64 = 2.0;
const BY_FIRE_HEAD: f64 = 0.3;
const ROTOR_BARS_AT: [f64; 2] = [0.3, 0.7];

pub fn half_width_of(opts: &Options) -> f64 {
    truthy_or(opts.radius, UNSTATED_HALF_WIDTH_METERS)
}

pub struct Centerline {
    pub points: Line,
    pub last: P,
    pub second_to_last: P,
    pub radius: f64,
}

impl Centerline {
    pub fn tip(&self) -> P {
        get_extended_point(self.last, self.second_to_last, self.radius)
    }

    pub fn walls(&self) -> Drawn<(Line, Line)> {
        Ok((
            compute_parallel_line_string(&self.points, self.radius)?,
            compute_parallel_line_string(&self.points, -self.radius)?,
        ))
    }
}

pub fn arrow_centerline(name: Name, base: &Geom, opts: &Options) -> Drawn<Centerline> {
    let radius = half_width_of(opts);
    let points = trim_line_end(line_of(base)?, radius * tip_overhang_of(name))?;
    let &[.., second_to_last, last] = points.as_slice() else {
        return Err(CannotDraw);
    };
    Ok(Centerline {
        points,
        last,
        second_to_last,
        radius,
    })
}

fn head_between(centerline: &Centerline, left: &[P], right: &[P]) -> Drawn<[P; 5]> {
    let (&[.., before_left, last_left], &[.., before_right, last_right]) = (left, right) else {
        return Err(CannotDraw);
    };
    let radius = centerline.radius;
    Ok([
        last_left,
        get_perpendicular_point(last_left, before_left, radius),
        centerline.tip(),
        get_perpendicular_point(last_right, before_right, -radius),
        last_right,
    ])
}

fn reversed(mut line: Line) -> Line {
    line.reverse();
    line
}

pub fn solid_arrow(centerline: &Centerline) -> Drawn<Vec<Line>> {
    let (left, right) = centerline.walls()?;
    let head = head_between(centerline, &left, &right)?;
    Ok(vec![left, head.to_vec(), reversed(right)])
}

struct Twist {
    last_left: P,
    last_right: P,
    start_left: P,
    start_right: P,
}

fn twist_walls(left: &mut Line, right: &mut Line, radius: f64) -> Drawn<Twist> {
    let (Some(last_left), Some(last_right)) = (left.pop(), right.pop()) else {
        return Err(CannotDraw);
    };
    let (Some(&before_left), Some(&before_right)) = (left.last(), right.last()) else {
        return Err(CannotDraw);
    };
    let (mut start_left, mut start_right) = (before_left, before_right);
    let leg = turf::distance(before_left, last_left);
    let twist = radius * TWIST_HALF_WIDTHS;
    if leg > twist {
        let t = 1.0 - twist / leg;
        start_left = lerp(before_left, last_left, t);
        start_right = lerp(before_right, last_right, t);
        left.push(start_left);
        right.push(start_right);
    }
    left.push(last_right);
    right.push(last_left);
    Ok(Twist {
        last_left,
        last_right,
        start_left,
        start_right,
    })
}

fn minus(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn edge_crossing(center: P, bar: P, start: P, edge: P) -> P {
    let denominator = cross(bar, edge);
    let along = if denominator != 0.0 {
        cross(bar, minus(center, start)) / denominator
    } else {
        0.0
    };
    [start[0] + along * edge[0], start[1] + along * edge[1]]
}

fn rotor_bars(twist: &Twist) -> [Line; 2] {
    let bar = minus(twist.last_right, twist.last_left);
    let left_edge = minus(twist.last_right, twist.start_left);
    let right_edge = minus(twist.last_left, twist.start_right);
    let from = lerp(twist.start_left, twist.start_right, 0.5);
    let to = lerp(twist.last_left, twist.last_right, 0.5);
    ROTOR_BARS_AT.map(|t| {
        let center = lerp(from, to, t);
        vec![
            edge_crossing(center, bar, twist.start_left, left_edge),
            edge_crossing(center, bar, twist.start_right, right_edge),
        ]
    })
}

fn twisted_arrow(centerline: &Centerline, with_bars: bool) -> Drawn<Vec<Line>> {
    let (mut left, mut right) = centerline.walls()?;
    let head = head_between(centerline, &left, &right)?;
    let twist = twist_walls(&mut left, &mut right, centerline.radius)?;
    let mut lines = vec![left, reversed(head.to_vec()), reversed(right)];
    if with_bars {
        lines.extend(rotor_bars(&twist));
    }
    Ok(lines)
}

fn feint_chevron(centerline: &Centerline) -> Line {
    let radius = centerline.radius;
    let bearing = turf::bearing(centerline.second_to_last, centerline.last);
    let apex_forward = radius * 2.25;
    let arm = radius * 3.7;
    let wing_center = turf::destination(centerline.last, apex_forward - arm * 0.6, bearing);
    vec![
        turf::destination(wing_center, arm * 0.8, bearing - 90.0),
        turf::destination(centerline.last, apex_forward, bearing),
        turf::destination(wing_center, arm * 0.8, bearing + 90.0),
    ]
}

fn main_attack_arrow(centerline: &Centerline, feint: bool) -> Drawn<Vec<Line>> {
    let (left, right) = centerline.walls()?;
    let mut head = create_main_attack_arrow(&centerline.points, &left, &right, centerline.radius)?;
    if feint {
        head.truncate(5);
    }
    let mut lines = vec![left, head, reversed(right)];
    if feint {
        lines.push(feint_chevron(centerline));
    }
    Ok(lines)
}

fn by_fire_marks(centerline: &Centerline) -> [Line; 3] {
    let radius = centerline.radius;
    let axis = turf::bearing(centerline.second_to_last, centerline.last);
    let bracket_at = turf::destination(centerline.tip(), radius * BY_FIRE_STANDOFF, axis);
    let shaft_end = turf::destination(bracket_at, radius * BY_FIRE_SHAFT, axis);
    let mut head = compute_arrowhead_points(bracket_at, shaft_end, radius * BY_FIRE_HEAD, 45.0);
    head.push(head[0]);
    [
        get_fire_position_bracket(bracket_at, axis, radius * BY_FIRE_BAR_HALF),
        vec![bracket_at, shaft_end],
        head,
    ]
}

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let centerline = arrow_centerline(name, base, opts)?;
    let lines = match name {
        Name::AttackHelicopterAxisOfAdvance => twisted_arrow(&centerline, true)?,
        Name::AviationAxisOfAdvance => twisted_arrow(&centerline, false)?,
        Name::MainAxisOfAdvance => main_attack_arrow(&centerline, false)?,
        Name::MainAxisOfAdvanceFeint => main_attack_arrow(&centerline, true)?,
        Name::Counterattack => vec![solid_arrow(&centerline)?.concat()],
        Name::CounterattackByFire => {
            let mut lines = vec![solid_arrow(&centerline)?.concat()];
            lines.extend(by_fire_marks(&centerline));
            lines
        }
        _ => solid_arrow(&centerline)?,
    };
    Ok(Geom::MultiLineString(lines))
}

fn twist_center(centerline: &Centerline) -> P {
    let Centerline {
        last,
        second_to_last,
        radius,
        ..
    } = *centerline;
    let leg = turf::distance(second_to_last, last);
    let back = if leg > 0.0 {
        ((radius * TWIST_HALF_WIDTHS) / leg).min(1.0) / 2.0
    } else {
        0.5
    };
    lerp(last, second_to_last, back)
}

fn span_near_arrowhead(centerline: &Centerline) -> Vec<P> {
    let Centerline {
        last,
        second_to_last,
        radius,
        ..
    } = *centerline;
    let length = turf::distance(second_to_last, last);
    if length == 0.0 {
        return vec![second_to_last, last];
    }
    vec![
        lerp(second_to_last, last, (1.0 - radius / length).max(0.0)),
        last,
    ]
}

pub fn run_label_points(centerline: &Centerline, fraction: f64) -> Vec<P> {
    label_coords_at_fraction(
        centerline.points[0],
        centerline.points[1],
        fraction,
        centerline.radius,
    )
}

pub fn labels(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let centerline = arrow_centerline(name, base, opts)?;
    let mut points = match name {
        Name::AttackHelicopterAxisOfAdvance => {
            let mut points = run_label_points(&centerline, 0.1);
            points.extend([twist_center(&centerline), centerline.second_to_last]);
            points
        }
        Name::AviationAxisOfAdvance => {
            let mut points = run_label_points(&centerline, 0.1);
            points.push(twist_center(&centerline));
            points
        }
        Name::AvenueOfApproach => {
            let (left, right) = centerline.walls()?;
            let mut points = span_near_arrowhead(&centerline);
            points.extend([left[0], right[0]]);
            points
        }
        _ => span_near_arrowhead(&centerline),
    };
    points.extend(centerline.points);
    Ok(Geom::MultiPoint(points))
}
