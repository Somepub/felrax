use crate::milgraphics::reference::core::js::{self, hypot, sign};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Line, P};
use std::f64::consts::{FRAC_PI_2, PI};

const EARTH_RADIUS: f64 = 6_378_137.0;

pub fn translate_coordinates(at: P, scale: f64, rotation: f64) -> P {
    let mut bearing = 90.0 - (rotation * 180.0) / PI;
    if bearing < 0.0 {
        bearing += 360.0;
    }
    turf::destination(at, scale, bearing)
}

pub fn create_circle(center: P, radius: f64) -> Vec<Line> {
    vec![turf::circle(center, radius, 60)]
}

pub fn get_perpendicular_point(last: P, second_last: P, offset: f64) -> P {
    turf::destination(last, offset, turf::bearing(second_last, last) + 90.0)
}

pub fn unit_vector(from: P, to: P) -> P {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let len = hypot(dx, dy);
    [dx / len, dy / len]
}

pub fn get_curve_tangent_at_end(curve: &[P], epsilon: usize) -> Drawn<P> {
    let n = curve.len();
    if n < 2 {
        return Err(CannotDraw);
    }
    let end = curve[n - 1];
    let start = curve[(n - 1).saturating_sub(epsilon)];
    let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
    let len = hypot(dx, dy);
    if len == 0.0 {
        return Err(CannotDraw);
    }
    Ok([dx / len, dy / len])
}

pub fn get_extended_point(last: P, second_last: P, length: f64) -> P {
    turf::destination(last, length * 1.5, turf::bearing(second_last, last))
}

pub fn trim_line_end(coords: &[P], meters: f64) -> Drawn<Line> {
    if coords.len() < 2 || meters <= 0.0 {
        return Ok(coords.to_vec());
    }
    let total = turf::length(coords);
    if total <= 0.0 {
        return Ok(coords.to_vec());
    }
    turf::line_slice_along(coords, 0.0, total - meters.min(total / 2.0))
}

pub fn get_midpoint(a: P, b: P) -> P {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

pub fn label_coords_at_fraction(p0: P, p1: P, t: f64, radius: f64) -> Vec<P> {
    let len = turf::distance(p0, p1);
    let half = if len > 0.0 { (radius / 2.0) / len } else { 0.0 };
    let at = |t: f64| [p0[0] + t * (p1[0] - p0[0]), p0[1] + t * (p1[1] - p0[1])];
    vec![at(t - half), at(t + half)]
}

pub fn project([lon, lat]: P) -> P {
    [
        EARTH_RADIUS * lon * PI / 180.0,
        EARTH_RADIUS * (PI / 4.0 + (lat * PI / 360.0)).tan().ln(),
    ]
}

pub fn unproject([x, y]: P) -> P {
    [
        (x / EARTH_RADIUS) * 180.0 / PI,
        (2.0 * (y / EARTH_RADIUS).exp().atan() - PI / 2.0) * 180.0 / PI,
    ]
}

pub fn mercator_scale(lat: f64) -> f64 {
    1.0 / ((lat.clamp(-85.0511, 85.0511) * PI) / 180.0).cos()
}

pub fn degree_direction_to_mercator([dx, dy]: P, lat: f64) -> P {
    let y = dy * mercator_scale(lat);
    let len = hypot(dx, y);
    if len > 0.0 {
        [dx / len, y / len]
    } else {
        [dx, dy]
    }
}

pub fn compute_parallel_line_string(coords: &[P], offset: f64) -> Drawn<Line> {
    let pts: Line = coords
        .iter()
        .enumerate()
        .filter(|&(i, point)| i == 0 || *point != coords[i - 1])
        .map(|(_, &point)| point)
        .collect();
    if pts.len() < 2 {
        return Err(CannotDraw);
    }
    let direction = |bearing: f64| {
        let angle = (bearing * PI) / 180.0;
        [angle.sin(), angle.cos()]
    };
    Ok(pts
        .iter()
        .enumerate()
        .map(|(i, &cur)| {
            let incoming = (i > 0).then(|| turf::bearing(cur, pts[i - 1]) + 180.0);
            let outgoing = (i < pts.len() - 1).then(|| turf::bearing(cur, pts[i + 1]));
            let [east, north] = match (incoming, outgoing) {
                (Some(incoming), Some(outgoing)) => {
                    let [ax, ay] = direction(incoming + 90.0);
                    let [bx, by] = direction(outgoing + 90.0);
                    let denom = 1.0 + ax * bx + ay * by;
                    if denom < 1e-12 {
                        [bx, by]
                    } else {
                        [(ax + bx) / denom, (ay + by) / denom]
                    }
                }
                (Some(bearing), None) | (None, Some(bearing)) => direction(bearing + 90.0),
                (None, None) => [0.0, 0.0],
            };
            let distance = offset * hypot(east, north);
            if distance == 0.0 {
                return cur;
            }
            let bearing = ((east * sign(offset)).atan2(north * sign(offset)) * 180.0) / PI;
            let [lon, lat] = turf::destination(cur, distance.abs(), bearing);
            [
                lon + 360.0 * js::round((cur[0] - lon) / 360.0),
                lat.clamp(-90.0, 90.0),
            ]
        })
        .collect())
}

pub fn get_polygon_center(rings: &[Line]) -> P {
    let centroid = turf::centroid(rings);
    if turf::boolean_point_in_polygon(centroid, rings) {
        centroid
    } else {
        turf::point_on_polygon(rings)
    }
}

pub fn compute_outer_tangents(c1: P, c2: P, radius: f64) -> Drawn<Vec<Line>> {
    if radius <= 0.0 || !(c1[0] + c1[1] + c2[0] + c2[1]).is_finite() {
        return Ok(Vec::new());
    }
    let dist = turf::distance(c1, c2);
    if !dist.is_finite() || dist == 0.0 {
        return Ok(Vec::new());
    }
    let theta = turf::bearing(c1, c2);
    let offset = radius.min(1.0).asin() * (180.0 / PI);
    let back = turf::bearing(c2, c1);
    Ok(vec![
        vec![
            turf::destination(c1, radius, theta + offset),
            turf::destination(c2, radius, back - offset),
        ],
        vec![
            turf::destination(c1, radius, theta - offset),
            turf::destination(c2, radius, back + offset),
        ],
    ])
}

pub fn create_circular_arc(
    center: P,
    rotation: f64,
    scale: f64,
    start_deg: f64,
    end_deg: f64,
    steps: usize,
) -> Line {
    let step = (end_deg - start_deg) / steps as f64;
    (0..=steps)
        .map(|i| {
            let mut bearing = 90.0 - (start_deg + i as f64 * step + rotation);
            if bearing < 0.0 {
                bearing += 360.0;
            }
            turf::destination(center, scale, bearing)
        })
        .collect()
}

pub fn arc_midpoint(center: P, rotation: f64, scale: f64, start_deg: f64, end_deg: f64) -> P {
    let start = start_deg % 360.0;
    let mut end = end_deg % 360.0;
    if end < start {
        end += 360.0;
    }
    let mut bearing = 90.0 - ((start + end) / 2.0 + rotation);
    if bearing < 0.0 {
        bearing += 360.0;
    }
    turf::destination(center, scale, bearing)
}

#[allow(clippy::too_many_arguments)]
pub fn generate_radial_line_strings(
    center: P,
    rotation: f64,
    scale: f64,
    start_deg: f64,
    end_deg: f64,
    line_length: f64,
    count: usize,
    gap_deg: f64,
) -> Drawn<Vec<Line>> {
    let effective = (end_deg - start_deg) - (count as f64 - 1.0) * gap_deg;
    if effective <= 0.0 {
        return Ok(Vec::new());
    }
    let segment = effective / count as f64;
    Ok((0..count)
        .map(|i| {
            let base_start = start_deg + i as f64 * (segment + gap_deg);
            let mid = arc_midpoint(center, rotation, scale, base_start, base_start + segment);
            let tip = turf::destination(mid, line_length, turf::bearing(center, mid));
            vec![tip, mid]
        })
        .collect())
}

#[allow(clippy::too_many_arguments)]
pub fn generate_arc_triangles_with_gap(
    center: P,
    scale: f64,
    rotation: f64,
    start_deg: f64,
    end_deg: f64,
    triangle_height: f64,
    count: usize,
    gap_deg: f64,
    as_polygon: bool,
) -> Drawn<Vec<Line>> {
    let effective = (end_deg - start_deg) - (count as f64 - 1.0) * gap_deg;
    if effective <= 0.0 {
        return Ok(Vec::new());
    }
    let arc = effective / count as f64;
    Ok((0..count)
        .map(|i| {
            let base_start = start_deg + i as f64 * (arc + gap_deg);
            let base_end = base_start + arc;
            let p1 = turf::destination(center, scale, 90.0 - (base_start + rotation));
            let p2 = turf::destination(center, scale, 90.0 - (base_end + rotation));
            let apex = compute_isosceles_apex_point(p1, p2, triangle_height, center);
            let mut triangle = vec![p1, apex, p2];
            if as_polygon {
                triangle.push(p1);
            }
            triangle
        })
        .collect())
}

pub fn compute_isosceles_apex_point(p1: P, p2: P, height: f64, center: P) -> P {
    let middle = turf::midpoint(p1, p2);
    turf::destination(middle, height, turf::bearing(middle, center))
}

pub fn compute_arrowhead_points(start: P, end: P, length: f64, arrow_deg: f64) -> Line {
    let bearing = turf::bearing(start, end);
    vec![
        turf::destination(end, length, bearing + 180.0 - arrow_deg),
        end,
        turf::destination(end, length, bearing + 180.0 + arrow_deg),
    ]
}

pub fn compute_arrowhead_points_projected(
    start: P,
    end: P,
    length: f64,
    arrow_deg: f64,
) -> Drawn<Line> {
    let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
    let len = hypot(dx, dy);
    if len == 0.0 {
        return Err(CannotDraw);
    }
    let (rx, ry) = (-dx / len, -dy / len);
    let angle = arrow_deg * PI / 180.0;
    let (sin, cos) = (angle.sin(), angle.cos());
    Ok(vec![
        [
            end[0] + (cos * rx - sin * ry) * length,
            end[1] + (sin * rx + cos * ry) * length,
        ],
        end,
        [
            end[0] + (cos * rx + sin * ry) * length,
            end[1] + (-sin * rx + cos * ry) * length,
        ],
    ])
}

pub fn create_arrow_head_polygon(tip: P, direction: P, ground_size: f64) -> Vec<Line> {
    let [ux, uy] = degree_direction_to_mercator(direction, tip[1]);
    let size = ground_size * mercator_scale(tip[1]);
    let at = project(tip);
    let (px, py) = (-uy, ux);
    let base = [at[0] - ux * size, at[1] - uy * size];
    let half = size / 2.0;
    let left = [base[0] + px * half, base[1] + py * half];
    let right = [base[0] - px * half, base[1] - py * half];
    vec![[at, left, right, at].map(unproject).to_vec()]
}

pub fn create_main_attack_arrow(
    base: &[P],
    left_base: &[P],
    right_base: &[P],
    radius: f64,
) -> Drawn<Line> {
    if base.len() < 2 || left_base.len() < 2 || right_base.len() < 2 {
        return Err(CannotDraw);
    }
    let last = base[base.len() - 1];
    let second = base[base.len() - 2];
    let last_left = left_base[left_base.len() - 1];
    let last_right = right_base[right_base.len() - 1];
    let left_head = get_perpendicular_point(last_left, left_base[left_base.len() - 2], radius);
    let right_head = get_perpendicular_point(last_right, right_base[right_base.len() - 2], -radius);
    let tip = get_extended_point(last, second, radius);
    let extended = get_extended_point(last, second, radius * 0.5);
    Ok(vec![
        last_left, left_head, tip, right_head, last_right, extended, last_left, extended,
        last_right,
    ])
}

pub fn create_extended_arrow(arrow: &[P], size: f64, line_bearing: f64) -> Line {
    let offset = size / 2.0;
    vec![
        turf::destination(arrow[arrow.len() - 1], offset, line_bearing - 90.0),
        turf::destination(arrow[1], -size * 0.6, line_bearing + 180.0),
        turf::destination(arrow[0], offset, line_bearing + 90.0),
    ]
}

pub fn create_direction_of_main_attack_arrow(base: &[P], size: f64) -> Drawn<Line> {
    if base.len() < 2 {
        return Err(CannotDraw);
    }
    let last = base[base.len() - 1];
    let second = base[base.len() - 2];
    let mut arrow = compute_arrowhead_points(second, last, size, 45.0);
    let extended = create_extended_arrow(&arrow, size, turf::bearing(second, last));
    let first = arrow[0];
    arrow.extend(extended);
    arrow.push(first);
    Ok(arrow)
}

pub fn feint_chevron_steps(with_main_head: bool) -> f64 {
    if with_main_head { 2.0 } else { 1.0 }
}

pub fn create_direction_of_feint_attack_arrow(
    base: &[P],
    size: f64,
    with_main_head: bool,
) -> Drawn<Vec<Line>> {
    if base.len() < 2 {
        return Err(CannotDraw);
    }
    let last = base[base.len() - 1];
    let second = base[base.len() - 2];
    let arrow = compute_arrowhead_points(second, last, size, 45.0);
    let extended = create_extended_arrow(
        &arrow,
        size * feint_chevron_steps(with_main_head),
        turf::bearing(second, last),
    );
    let head = if with_main_head {
        create_direction_of_main_attack_arrow(base, size)?
    } else {
        arrow
    };
    Ok(vec![head, extended])
}

pub fn create_semicircle(
    start: P,
    end: P,
    bearing: f64,
    amplitude: f64,
    steps: usize,
    flip: bool,
) -> Drawn<Line> {
    let mut arc = vec![start];
    let distance = turf::distance(start, end);
    let perpendicular = if flip { bearing + 90.0 } else { bearing - 90.0 };
    for i in 1..steps {
        let t = i as f64 / steps as f64;
        let base = turf::along(&[start, end], t * distance)?;
        let x = (t - 0.5) * distance;
        let radius = distance / 2.0;
        let height = (radius * radius - x * x).max(0.0).sqrt();
        arc.push(turf::destination(
            base,
            (height / radius) * amplitude,
            perpendicular,
        ));
    }
    arc.push(end);
    Ok(arc)
}

pub fn create_s_curve(a: P, b: P, c: P, steps: usize) -> Line {
    let (pa, pb, pc) = (project(a), project(b), project(c));
    let (px, py) = (pb[0] - pa[0], pb[1] - pa[1]);
    let chord = hypot(px, py);
    if chord == 0.0 {
        return vec![a, b];
    }
    let (ux, uy) = (px / chord, py / chord);
    let offset = (pc[0] - pa[0]) * -uy + (pc[1] - pa[1]) * ux;
    let side = if offset >= 0.0 { 1.0 } else { -1.0 };
    let radius = offset.abs().min(chord * 0.24);
    if radius <= 0.0 {
        return vec![a, b];
    }
    let phi = ((2.0 * radius) / chord).min(1.0).asin() * side;
    let (sin, cos) = (phi.sin(), phi.cos());
    let (wx, wy) = (ux * cos + uy * sin, -ux * sin + uy * cos);
    let (nx, ny) = (-wy, wx);
    let straight = (chord * phi.cos() - 2.0 * radius).max(0.0);
    let at = (pc[0] - pa[0]) * wx + (pc[1] - pa[1]) * wy;
    let lead = straight.min((straight * 0.4).max(at - radius));
    let place = |d: f64, l: f64| {
        [
            pa[0] + wx * d + nx * l * side,
            pa[1] + wy * d + ny * l * side,
        ]
    };
    let mut out = vec![pa, place(lead, 0.0)];
    for i in 1..=steps {
        let t = (i as f64 / steps as f64) * FRAC_PI_2;
        out.push(place(lead + radius * t.sin(), radius * (1.0 - t.cos())));
    }
    for i in 1..=steps {
        let t = (i as f64 / steps as f64) * FRAC_PI_2;
        out.push(place(
            lead + radius + radius * (1.0 - t.cos()),
            radius + radius * t.sin(),
        ));
    }
    out.push(pb);
    out.into_iter().map(unproject).collect()
}

pub fn generate_zig_zag(
    centerline: &[P],
    width_units: f64,
    meters_per_unit: f64,
    teeth: usize,
) -> Drawn<Line> {
    if centerline.len() < 2 {
        return Ok(Vec::new());
    }
    let projected: Line = centerline.iter().copied().map(project).collect();
    let ([mx, my], [ux, uy]) = get_point_and_unit_vector_at(&projected, 0.5)?;
    let (px, py) = (-uy, ux);
    let width = width_units * meters_per_unit * mercator_scale(unproject([mx, my])[1]);
    let amplitude = width * 0.15;
    let steps = teeth * 2;
    Ok((0..=steps)
        .map(|i| {
            let across = -width / 2.0 + (i as f64 / steps as f64) * width;
            let along = if i % 2 == 0 { amplitude } else { -amplitude };
            unproject([mx + across * px + along * ux, my + across * py + along * uy])
        })
        .collect())
}

pub fn simple_line_to_crowbar(coords: &[P], hook: f64, left: bool) -> Drawn<Line> {
    let (Some(&start), Some(&end)) = (coords.first(), coords.last()) else {
        return Err(CannotDraw);
    };
    let bearing = turf::bearing(start, end);
    let side = if left { -1.0 } else { 1.0 };
    Ok(vec![
        turf::destination(start, hook, bearing + side * 135.0),
        start,
        end,
        turf::destination(end, hook, bearing + side * 45.0),
    ])
}

pub fn passage_line_graphic(coords: &[P], hook: f64) -> Drawn<Vec<Line>> {
    let (Some(&start), Some(&end)) = (coords.first(), coords.last()) else {
        return Err(CannotDraw);
    };
    let bearing = turf::bearing(start, end);
    Ok(vec![
        vec![
            turf::destination(end, hook, bearing - 45.0),
            end,
            turf::destination(end, hook, bearing + 45.0),
        ],
        vec![start, end],
        vec![
            turf::destination(start, hook, bearing - 135.0),
            start,
            turf::destination(start, hook, bearing + 135.0),
        ],
    ])
}

pub fn get_bridge_label_points(coords: &[P], distance: f64) -> Drawn<Vec<P>> {
    let &[start, stop, ..] = coords else {
        return Err(CannotDraw);
    };
    Ok(vec![
        get_midpoint(start, stop),
        get_extended_point(stop, start, distance),
    ])
}

pub fn get_point_and_unit_vector_at(coords: &[P], percent: f64) -> Drawn<(P, P)> {
    let total: f64 = coords
        .windows(2)
        .map(|pair| hypot(pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]))
        .sum();
    let target = total * percent;
    let mut accumulated = 0.0;
    for (i, pair) in coords.windows(2).enumerate() {
        let (dx, dy) = (pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
        let d = hypot(dx, dy);
        if accumulated + d >= target || i == coords.len() - 2 {
            let t = if d == 0.0 {
                0.0
            } else {
                (target - accumulated) / d
            };
            return Ok(([pair[0][0] + dx * t, pair[0][1] + dy * t], [dx / d, dy / d]));
        }
        accumulated += d;
    }
    Err(CannotDraw)
}

pub fn get_fire_position_bracket(start: P, bearing: f64, bar_half: f64) -> Line {
    let feather = bar_half * 0.95;
    let top = turf::destination(start, bar_half, bearing - 90.0);
    let bottom = turf::destination(start, bar_half, bearing + 90.0);
    vec![
        turf::destination(top, feather, bearing - 135.0),
        top,
        bottom,
        turf::destination(bottom, feather, bearing + 135.0),
    ]
}

pub fn get_attack_by_fire_symbol(start: P, end: P, bar_half: f64) -> Vec<Line> {
    vec![
        get_fire_position_bracket(start, turf::bearing(start, end), bar_half),
        vec![start, end],
        compute_arrowhead_points(start, end, bar_half * 0.52, 45.0),
    ]
}

pub fn get_breach_arrow(
    base: &[P],
    size: f64,
    top_buffer: f64,
    bottom_buffer: f64,
    tick_share: f64,
) -> Drawn<Vec<Line>> {
    let offset = compute_parallel_line_string(base, size)?;
    let bearing = turf::bearing(offset[0], offset[1]);
    let tick = vec![
        turf::destination(offset[1], size * tick_share, bearing + top_buffer),
        turf::destination(offset[1], size * tick_share, bearing + bottom_buffer),
    ];
    Ok(vec![offset, tick])
}

pub fn get_bypass_arrow(base: &[P], size: f64) -> Drawn<Vec<Line>> {
    let offset = compute_parallel_line_string(base, size)?;
    let head = compute_arrowhead_points(
        offset[offset.len() - 2],
        offset[offset.len() - 1],
        (size / 2.0).abs(),
        45.0,
    );
    Ok(vec![offset, head])
}

pub fn get_clear_graphic(base: &[P], size: f64, half_height: Option<f64>) -> Drawn<Vec<Line>> {
    let mut out = get_bypass_arrow(base, -size)?;
    let bottom_arrow = get_bypass_arrow(base, size)?;
    let middle =
        compute_arrowhead_points(base[base.len() - 2], base[base.len() - 1], size / 2.0, 45.0);
    let (top_at, bottom_at) = (out[0][1], bottom_arrow[0][1]);
    let bearing = turf::bearing(top_at, bottom_at);
    let overhang = half_height.map_or(size * 0.75, |half| (half - size.abs()).max(0.0));
    let bar = vec![
        turf::destination(top_at, overhang, bearing - 180.0),
        turf::destination(bottom_at, overhang, bearing),
    ];
    out.extend(bottom_arrow);
    out.push(base.to_vec());
    out.push(middle);
    out.push(bar);
    Ok(out)
}

pub fn get_penetration_arrow_graphic(base: &[P], size: f64) -> Drawn<Vec<Line>> {
    if base.len() < 2 {
        return Err(CannotDraw);
    }
    let middle =
        compute_arrowhead_points(base[base.len() - 2], base[base.len() - 1], size / 2.0, 45.0);
    let bearing = turf::bearing(base[0], base[1]);
    let half = size * 3.0;
    Ok(vec![
        base.to_vec(),
        middle,
        vec![
            turf::destination(base[1], half, bearing + 90.0),
            turf::destination(base[1], half, bearing - 90.0),
        ],
    ])
}

pub fn get_disrupt_graphic(base: &[P], size: f64) -> Drawn<Vec<Line>> {
    if base.len() < 2 {
        return Err(CannotDraw);
    }
    let (p0, p1) = (project(base[0]), project(base[1]));
    let (dx, dy) = (p1[0] - p0[0], p1[1] - p0[1]);
    let len = hypot(dx, dy);
    if len == 0.0 {
        return Err(CannotDraw);
    }
    let (ux, uy) = (dx / len, dy / len);
    let (px, py) = (-uy, ux);
    let middle = [(p0[0] + p1[0]) / 2.0, (p0[1] + p1[1]) / 2.0];
    let short = (size * 0.5).max((len / 2.0 - size) * 1.25);
    let top_end = [middle[0] + ux * short, middle[1] + uy * short];
    let top = vec![
        [middle[0] - px * size, middle[1] - py * size],
        [top_end[0] - px * size, top_end[1] - py * size],
    ];
    let bottom_length = len - short;
    let bottom_end = [
        middle[0] + ux * bottom_length,
        middle[1] + uy * bottom_length,
    ];
    let bottom = vec![
        [middle[0] + px * size, middle[1] + py * size],
        [bottom_end[0] + px * size, bottom_end[1] + py * size],
    ];
    let back = |line: Line| line.into_iter().map(unproject).collect::<Line>();
    let top_arrow = compute_arrowhead_points_projected(top[0], top[1], size / 2.0, 45.0)?;
    let bottom_arrow = compute_arrowhead_points_projected(bottom[0], bottom[1], size / 2.0, 45.0)?;
    let middle_arrow = compute_arrowhead_points_projected(p0, p1, size / 2.0, 45.0)?;
    let connector = vec![top[0], middle, bottom[0]];
    Ok(vec![
        back(top),
        back(top_arrow),
        back(bottom),
        back(bottom_arrow),
        base.to_vec(),
        back(middle_arrow),
        back(connector),
    ])
}

pub fn get_cane_arrow(base: &[P], arrow_size: f64, mirrored: bool) -> Drawn<Vec<Line>> {
    let &[start, end, ..] = base else {
        return Ok(Vec::new());
    };
    let bearing = turf::bearing(start, end);
    let side = if mirrored { 1.0 } else { -1.0 };
    let center = turf::destination(start, arrow_size, bearing + side * 90.0);
    let arc = if mirrored {
        let mut arc = turf::line_arc(center, arrow_size, bearing + 90.0, bearing + 270.0, 64);
        arc.reverse();
        arc
    } else {
        turf::line_arc(center, arrow_size, bearing + 90.0, bearing + 270.0, 64)
    };
    Ok(vec![
        base.to_vec(),
        compute_arrowhead_points(start, end, arrow_size.abs(), 45.0),
        arc,
    ])
}

pub fn get_block_arrow(base: &[P], size: f64) -> Drawn<Line> {
    if base.len() < 2 {
        return Err(CannotDraw);
    }
    let bearing = turf::bearing(base[0], base[1]);
    let mut out = base.to_vec();
    out.push(turf::destination(base[1], size, bearing + 90.0));
    out.push(turf::destination(base[1], size, bearing - 90.0));
    Ok(out)
}
