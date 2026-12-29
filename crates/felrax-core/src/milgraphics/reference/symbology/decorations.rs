use crate::milgraphics::reference::core::js::{self, hypot};
use crate::milgraphics::reference::symbology::style::measure_text;
use crate::milgraphics::reference::types::{Align, Font, Line, P};
use std::f64::consts::PI;

pub fn segment_length(a: P, b: P) -> f64 {
    hypot(b[0] - a[0], b[1] - a[1])
}

pub fn lerp(a: P, b: P, t: f64) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

pub fn path_length(path: &[P]) -> f64 {
    path.windows(2)
        .map(|pair| segment_length(pair[0], pair[1]))
        .sum()
}

pub fn split_path_around(path: &[P], at: f64, half_gap: f64) -> Vec<Line> {
    if path.len() < 2 {
        return Vec::new();
    }
    let (from, to) = (at - half_gap, at + half_gap);
    let (mut before, mut after) = (Line::new(), Line::new());
    let mut walked = 0.0;
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let seg = segment_length(a, b);
        if seg == 0.0 {
            continue;
        }
        let end = walked + seg;
        let cut = |d: f64| lerp(a, b, (d - walked) / seg);
        if walked < from {
            if before.is_empty() {
                before.push(a);
            }
            before.push(if end <= from { b } else { cut(from) });
        }
        if end > to {
            if after.is_empty() {
                after.push(if walked >= to { a } else { cut(to) });
            }
            after.push(b);
        }
        walked = end;
    }
    [before, after]
        .into_iter()
        .filter(|run| run.len() >= 2)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gap {
    pub at: f64,
    pub half_gap: f64,
}

pub fn split_path_around_all(path: &[P], gaps: &[Gap]) -> Vec<Line> {
    if path.len() < 2 {
        return Vec::new();
    }
    let total = path_length(path);
    let mut cuts: Vec<(f64, f64)> = gaps
        .iter()
        .map(|gap| {
            (
                (gap.at - gap.half_gap).max(0.0),
                (gap.at + gap.half_gap).min(total),
            )
        })
        .filter(|&(from, to)| to > from)
        .collect();
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    if cuts.is_empty() {
        return vec![path.to_vec()];
    }
    let mut merged: Vec<(f64, f64)> = vec![cuts[0]];
    for &(from, to) in &cuts[1..] {
        let last = merged.len() - 1;
        if from <= merged[last].1 {
            merged[last].1 = merged[last].1.max(to);
        } else {
            merged.push((from, to));
        }
    }
    let mut runs = Vec::new();
    let mut cursor = 0.0;
    for (from, to) in merged {
        if from > cursor {
            runs.push(path_between(path, cursor, from));
        }
        cursor = to;
    }
    if cursor < total {
        runs.push(path_between(path, cursor, total));
    }
    runs.retain(|run| run.len() >= 2);
    runs
}

pub fn path_between(path: &[P], from: f64, to: f64) -> Line {
    let mut out = Line::new();
    let mut walked = 0.0;
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let seg = segment_length(a, b);
        if seg == 0.0 {
            continue;
        }
        let end = walked + seg;
        let at = |d: f64| lerp(a, b, (d - walked) / seg);
        if end > from && walked < to {
            if out.is_empty() {
                out.push(if walked >= from { a } else { at(from) });
            }
            out.push(if end <= to { b } else { at(to) });
        }
        walked = end;
    }
    out
}

pub fn center_segment_index(coords: &[P]) -> usize {
    let lengths: Vec<f64> = coords
        .windows(2)
        .map(|pair| segment_length(pair[0], pair[1]))
        .collect();
    let mut total = 0.0;
    for length in &lengths {
        total += length;
    }
    let mut traveled = 0.0;
    for (i, length) in lengths.iter().enumerate() {
        traveled += length;
        if traveled >= total / 2.0 {
            return i;
        }
    }
    lengths.len().saturating_sub(1)
}

pub fn text_width(text: &str, font: Font, scale: f64) -> f64 {
    measure_text(text, font) * scale
}

const DECORATION_MAX_SHARE_CLOSED: f64 = 0.1;
const DECORATION_MAX_SHARE_OPEN: f64 = 0.05;
pub const DECORATION_MIN_PX: f64 = 3.0;

pub fn decoration_scale(path: &[P], closed: bool, resolution: f64, height_px: f64) -> f64 {
    decoration_scale_with(
        path,
        closed,
        resolution,
        height_px,
        height_px,
        DECORATION_MIN_PX,
    )
}

pub fn decoration_scale_with(
    path: &[P],
    closed: bool,
    resolution: f64,
    height_px: f64,
    footprint_px: f64,
    min_px: f64,
) -> f64 {
    let available_px = if closed {
        let (min, max) = extent(path);
        (max[0] - min[0]).min(max[1] - min[1]) / resolution
    } else {
        path_length(path) / resolution
    };
    let share = if closed {
        DECORATION_MAX_SHARE_CLOSED
    } else {
        DECORATION_MAX_SHARE_OPEN
    };
    let scale = ((available_px * share) / height_px.max(footprint_px)).clamp(0.0, 1.0);
    if height_px * scale < min_px {
        0.0
    } else {
        scale
    }
}

pub fn extent(path: &[P]) -> (P, P) {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for point in path {
        for axis in 0..2 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    (min, max)
}

const END_MARK_MAX_SHARE: f64 = 0.3;

pub fn end_mark_scale(path: &[P], resolution: f64, mark_px: f64) -> f64 {
    let available_px = path_length(path) / resolution;
    let scale = ((available_px * END_MARK_MAX_SHARE) / mark_px).clamp(0.0, 1.0);
    if mark_px * scale < DECORATION_MIN_PX {
        0.0
    } else {
        scale
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndFrame {
    pub origin: P,
    pub u: P,
    pub v: P,
}

pub fn end_frame(path: &[P], at_start: bool) -> Option<EndFrame> {
    if path.len() < 2 {
        return None;
    }
    let (p, q) = if at_start {
        (path[0], path[1])
    } else {
        (path[path.len() - 1], path[path.len() - 2])
    };
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let len = hypot(dx, dy);
    if len == 0.0 {
        return None;
    }
    let u = [dx / len, dy / len];
    Some(EndFrame {
        origin: p,
        u,
        v: [-u[1], u[0]],
    })
}

pub fn solid_arrow_head(from: P, tip: P, size_map: f64, half_angle_deg: f64) -> Option<Line> {
    let (dx, dy) = (tip[0] - from[0], tip[1] - from[1]);
    let len = hypot(dx, dy);
    if len == 0.0 || size_map <= 0.0 {
        return None;
    }
    let theta = (half_angle_deg * PI) / 180.0;
    let barb = |sign: f64| {
        let (cos, sin) = ((sign * theta).cos(), (sign * theta).sin());
        let bx = (-dx / len) * cos - (-dy / len) * sin;
        let by = (-dx / len) * sin + (-dy / len) * cos;
        [tip[0] + bx * size_map, tip[1] + by * size_map]
    };
    Some(vec![tip, barb(-1.0), barb(1.0), tip])
}

pub const OBSTACLE_TOOTH_HEIGHT_PX: f64 = 10.0;
pub const OBSTACLE_TOOTH_BASE_PX: f64 = 10.0;
pub const OBSTACLE_TOOTH_GAP_PX: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToothSize {
    pub height_map: f64,
    pub base_map: f64,
    pub gap_map: f64,
    pub height_px: f64,
}

pub fn obstacle_tooth_size(path: &[P], closed: bool, resolution: f64) -> ToothSize {
    let scale = decoration_scale(path, closed, resolution, OBSTACLE_TOOTH_HEIGHT_PX);
    ToothSize {
        height_map: OBSTACLE_TOOTH_HEIGHT_PX * scale * resolution,
        base_map: OBSTACLE_TOOTH_BASE_PX * scale * resolution,
        gap_map: OBSTACLE_TOOTH_GAP_PX * scale * resolution,
        height_px: OBSTACLE_TOOTH_HEIGHT_PX * scale,
    }
}

pub const ENCIRCLEMENT_TOOTH_COUNT: f64 = 10.0;
pub const ENCIRCLEMENT_TOOTH_BASE_SHARE: f64 = 0.4;
const ENCIRCLEMENT_TOOTH_HEIGHT_SHARE: f64 = 0.9;
pub const ENCIRCLEMENT_TOOTH_MAX_BASE_PX: f64 = 60.0;

pub fn encirclement_tooth_size(ring: &[P], resolution: f64) -> ToothSize {
    let perimeter_px = path_length(ring) / resolution;
    let base_px = ((perimeter_px / ENCIRCLEMENT_TOOTH_COUNT) * ENCIRCLEMENT_TOOTH_BASE_SHARE)
        .min(ENCIRCLEMENT_TOOTH_MAX_BASE_PX);
    let shown = if base_px >= DECORATION_MIN_PX {
        base_px
    } else {
        0.0
    };
    let gap_px = (shown * (1.0 - ENCIRCLEMENT_TOOTH_BASE_SHARE)) / ENCIRCLEMENT_TOOTH_BASE_SHARE;
    ToothSize {
        height_map: shown * ENCIRCLEMENT_TOOTH_HEIGHT_SHARE * resolution,
        base_map: shown * resolution,
        gap_map: gap_px * resolution,
        height_px: shown * ENCIRCLEMENT_TOOTH_HEIGHT_SHARE,
    }
}

const CORNER_DEGREES: f64 = 30.0;

pub fn split_at_corners(path: &[P]) -> Vec<Line> {
    split_at_corners_of(path, CORNER_DEGREES)
}

pub fn split_at_corners_of(path: &[P], corner_degrees: f64) -> Vec<Line> {
    if path.len() < 3 {
        return vec![path.to_vec()];
    }
    let limit = ((corner_degrees * PI) / 180.0).cos();
    let direction = |a: P, b: P| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let n = hypot(dx, dy);
        (n != 0.0).then(|| [dx / n, dy / n])
    };
    let mut runs = Vec::new();
    let mut run = vec![path[0]];
    for i in 1..path.len() - 1 {
        run.push(path[i]);
        if let (Some(before), Some(after)) = (
            direction(path[i - 1], path[i]),
            direction(path[i], path[i + 1]),
        ) && before[0] * after[0] + before[1] * after[1] < limit
        {
            runs.push(std::mem::replace(&mut run, vec![path[i]]));
        }
    }
    run.push(path[path.len() - 1]);
    runs.push(run);
    runs
}

#[derive(Debug, Clone, PartialEq)]
pub struct PathCut {
    pub outline: Vec<Line>,
    pub before: Line,
    pub after: Line,
    pub gap_a: P,
    pub gap_b: P,
    pub center: P,
}

pub fn cut_gap_along_path(path: &[P], index: usize, t: f64, half_gap: f64) -> PathCut {
    let middle = path_length(&path[..=index]) + segment_length(path[index], path[index + 1]) * t;
    let total = path_length(path);
    let a = (middle - half_gap).max(0.0);
    let b = (middle + half_gap).min(total);
    let before = if a > 0.0 {
        path_between(path, 0.0, a)
    } else {
        vec![path[0]]
    };
    let after = if b < total {
        path_between(path, b, total)
    } else {
        vec![path[path.len() - 1]]
    };
    let center_run = path_between(path, 0.0, middle);
    let mut outline = split_at_corners(&before);
    outline.extend(split_at_corners(&after));
    outline.retain(|run| run.len() > 1 && path_length(run) > 0.0);
    PathCut {
        outline,
        gap_a: before.last().copied().unwrap_or(path[0]),
        gap_b: after.first().copied().unwrap_or(path[path.len() - 1]),
        center: center_run.last().copied().unwrap_or(path[0]),
        before,
        after,
    }
}

fn straight_stretch(
    path: &[P],
    index: usize,
    t: f64,
    closed: bool,
    max_turn_degrees: f64,
) -> (f64, f64) {
    let m = path.len() as i64 - 1;
    let segment = |j: i64| {
        let k = if closed && m > 0 { j.rem_euclid(m) } else { j };
        if k < 0 || k >= m {
            return None;
        }
        let (a, b) = (path[k as usize], path[k as usize + 1]);
        Some((b[0] - a[0], b[1] - a[1], segment_length(a, b)))
    };
    let Some((here_dx, here_dy, here_length)) = segment(index as i64).filter(|here| here.2 != 0.0)
    else {
        return (0.0, 0.0);
    };
    let limit = ((max_turn_degrees * PI) / 180.0).cos();
    let walk = |step: i64| {
        let mut total = 0.0;
        for n in 1..m {
            let Some((dx, dy, length)) = segment(index as i64 + step * n) else {
                break;
            };
            if length == 0.0 {
                continue;
            }
            if (dx * here_dx + dy * here_dy) / (length * here_length) < limit {
                break;
            }
            total += length;
        }
        total
    };
    (
        here_length * t + walk(-1),
        here_length * (1.0 - t) + walk(1),
    )
}

pub fn joined_at_seam(runs: Vec<Line>, walk: &[P]) -> Vec<Line> {
    if runs.len() < 2 {
        return runs;
    }
    let first = &runs[0];
    let last = &runs[runs.len() - 1];
    if first.first() != walk.first()
        || last.last() != walk.last()
        || first.is_empty()
        || last.is_empty()
    {
        return runs;
    }
    let mut seam = last.clone();
    seam.extend_from_slice(&first[1..]);
    let mut out = vec![seam];
    out.extend_from_slice(&runs[1..runs.len() - 1]);
    out
}

pub fn run_vector(path: &[P], index: usize, t: f64, closed: bool) -> P {
    let (a, b) = (path[index], path[index + 1]);
    let length = segment_length(a, b);
    if length == 0.0 {
        return [0.0, 0.0];
    }
    let (before, after) = straight_stretch(path, index, t, closed, CORNER_DEGREES);
    let run = length.max(before + after);
    [
        ((b[0] - a[0]) / length) * run,
        ((b[1] - a[1]) / length) * run,
    ]
}

const GAP_EDGE_DEGREES: f64 = 45.0;

pub fn gap_fits(path: &[P], index: usize, t: f64, half_gap: f64, closed: bool) -> bool {
    let (before, after) = straight_stretch(path, index, t, closed, GAP_EDGE_DEGREES);
    half_gap < before.min(after)
}

pub fn topmost_segment_index(ring: &[P]) -> usize {
    let mut best = 0;
    let mut best_y = f64::NEG_INFINITY;
    for (i, pair) in ring.windows(2).enumerate() {
        let y = (pair[0][1] + pair[1][1]) / 2.0;
        if y > best_y {
            best_y = y;
            best = i;
        }
    }
    best
}

const MAX_RUN_ITEMS: f64 = 200_000.0;

pub fn centred_run(total: f64, item_length: f64, gap: f64) -> Vec<f64> {
    let unit = item_length + gap;
    if unit <= 0.0 || item_length <= 0.0 {
        return Vec::new();
    }
    let count = ((total + gap) / unit).floor();
    if count.is_nan() || count < 1.0 || count > MAX_RUN_ITEMS {
        return Vec::new();
    }
    let start_at = (total - (count * item_length + (count - 1.0) * gap)) / 2.0;
    (0..count as usize)
        .map(|i| start_at + i as f64 * unit)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Located {
    pub point: P,
    pub dir: P,
}

pub fn along_run(
    run: &[P],
    item_length: f64,
    gap: f64,
    item: &dyn Fn(Located, Located) -> Line,
) -> Line {
    let mut cumulative = vec![0.0];
    for pair in run.windows(2) {
        cumulative.push(cumulative[cumulative.len() - 1] + segment_length(pair[0], pair[1]));
    }
    let total = cumulative[cumulative.len() - 1];
    let mut locator = PathLocator {
        path: run,
        cumulative: &cumulative,
        i: 0,
    };
    let mut out = Line::new();
    let mut next = 1;
    for from in centred_run(total, item_length, gap) {
        while next < run.len() && cumulative[next] <= from {
            out.push(run[next]);
            next += 1;
        }
        let left = locator.at(from);
        let right = locator.at(from + item_length);
        out.extend(item(left, right));
        while next < run.len() && cumulative[next] <= from + item_length {
            next += 1;
        }
    }
    out.extend(run.iter().skip(next));
    out
}

pub struct PathLocator<'a> {
    path: &'a [P],
    cumulative: &'a [f64],
    i: usize,
}

impl<'a> PathLocator<'a> {
    pub fn at(&mut self, distance: f64) -> Located {
        let d = distance.max(0.0);
        if d < self.cumulative[self.i] {
            self.i = 0;
        }
        while self.i + 1 < self.path.len() {
            let length = self.cumulative[self.i + 1] - self.cumulative[self.i];
            if length != 0.0 && d - self.cumulative[self.i] <= length {
                let (a, b) = (self.path[self.i], self.path[self.i + 1]);
                let segment = segment_length(a, b);
                let dir = [(b[0] - a[0]) / segment, (b[1] - a[1]) / segment];
                let along = d - self.cumulative[self.i];
                return Located {
                    point: [a[0] + dir[0] * along, a[1] + dir[1] * along],
                    dir,
                };
            }
            self.i += 1;
        }
        self.i = self.path.len().saturating_sub(2);
        path_point_at(self.path, d)
    }
}

pub fn crenellated_path(
    path: &[P],
    height_map: f64,
    base_map: f64,
    gap_map: f64,
    side: f64,
) -> Line {
    if path.len() < 2 || base_map <= 0.0 {
        return path.to_vec();
    }
    let mut out = vec![path[0]];
    for run in split_at_corners(path) {
        out.extend(along_run(&run, base_map, gap_map, &|left, right| {
            let dx = right.point[0] - left.point[0];
            let dy = right.point[1] - left.point[1];
            let n = js::truthy_or(Some(hypot(dx, dy)), 1.0);
            vec![
                left.point,
                [
                    (left.point[0] + right.point[0]) / 2.0 + (-dy / n) * side * height_map,
                    (left.point[1] + right.point[1]) / 2.0 + (dx / n) * side * height_map,
                ],
                right.point,
            ]
        }));
    }
    out
}

pub fn angle_between(a: f64, b: f64) -> f64 {
    let d = (a - b).abs() % (2.0 * PI);
    if d > PI { 2.0 * PI - d } else { d }
}

pub fn cut_arc_at_label(points: &[P], center: P, axis: f64, half_gap: f64) -> Line {
    if points.len() < 2 {
        return points.to_vec();
    }
    let clearance = |p: P| angle_between((p[1] - center[1]).atan2(p[0] - center[0]), axis);
    let from_start = clearance(points[0]) <= clearance(points[points.len() - 1]);
    let mut seq = points.to_vec();
    if !from_start {
        seq.reverse();
    }
    let mut i = 0;
    while i < seq.len() && clearance(seq[i]) < half_gap {
        i += 1;
    }
    if i == 0 {
        return points.to_vec();
    }
    if i >= seq.len() {
        return Vec::new();
    }
    let before = clearance(seq[i - 1]);
    let after = clearance(seq[i]);
    let t = if after > before {
        (half_gap - before) / (after - before)
    } else {
        0.0
    };
    let mut kept = vec![[
        seq[i - 1][0] + t * (seq[i][0] - seq[i - 1][0]),
        seq[i - 1][1] + t * (seq[i][1] - seq[i - 1][1]),
    ]];
    kept.extend_from_slice(&seq[i..]);
    if !from_start {
        kept.reverse();
    }
    kept
}

pub fn upright_rotation(from: P, to: P) -> f64 {
    let mut rotation = -(to[1] - from[1]).atan2(to[0] - from[0]);
    if upright_flipped(from, to) {
        rotation += PI;
    }
    if rotation > PI {
        rotation -= 2.0 * PI;
    }
    rotation
}

pub fn upright_flipped(from: P, to: P) -> bool {
    let raw = -(to[1] - from[1]).atan2(to[0] - from[0]);
    raw >= PI / 2.0 || raw < -PI / 2.0
}

pub fn align_along(align: Align, from: P, to: P) -> Align {
    if align == Align::Center || !upright_flipped(from, to) {
        return align;
    }
    if align == Align::Left {
        Align::Right
    } else {
        Align::Left
    }
}

pub fn offset_above(anchor: P, a: P, b: P, resolution: f64, offset_px: f64) -> P {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = hypot(dx, dy);
    if len == 0.0 {
        return anchor;
    }
    let (mut nx, mut ny) = (-dy / len, dx / len);
    if ny < 0.0 || (ny == 0.0 && nx > 0.0) {
        nx = -nx;
        ny = -ny;
    }
    let offset = offset_px * resolution.abs();
    [anchor[0] + nx * offset, anchor[1] + ny * offset]
}

pub fn offset_below(anchor: P, a: P, b: P, resolution: f64, offset_px: f64) -> P {
    let [x, y] = offset_above(anchor, a, b, resolution, offset_px);
    [2.0 * anchor[0] - x, 2.0 * anchor[1] - y]
}

pub fn ring_is_clockwise(ring: &[P]) -> bool {
    let mut sum = 0.0;
    for pair in ring.windows(2) {
        sum += (pair[1][0] - pair[0][0]) * (pair[1][1] + pair[0][1]);
    }
    sum > 0.0
}

pub fn path_point_at(path: &[P], distance: f64) -> Located {
    let mut remaining = distance.max(0.0);
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = segment_length(a, b);
        if length == 0.0 {
            continue;
        }
        let dir = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
        if remaining <= length {
            return Located {
                point: [a[0] + dir[0] * remaining, a[1] + dir[1] * remaining],
                dir,
            };
        }
        remaining -= length;
    }
    let &[.., a, b] = path else {
        return Located {
            point: path.first().copied().unwrap_or([f64::NAN; 2]),
            dir: [0.0, 0.0],
        };
    };
    let length = js::truthy_or(Some(segment_length(a, b)), 1.0);
    Located {
        point: b,
        dir: [(b[0] - a[0]) / length, (b[1] - a[1]) / length],
    }
}

pub fn up_sign(dir: P) -> f64 {
    if dir[0] >= 0.0 { 1.0 } else { -1.0 }
}

pub fn obstacle_ring(ring: &[P], resolution: f64, outward: bool) -> Line {
    let size = obstacle_tooth_size(ring, true, resolution);
    if size.height_map <= 0.0 {
        return ring.to_vec();
    }
    let side = if outward == ring_is_clockwise(ring) {
        1.0
    } else {
        -1.0
    };
    crenellated_path(ring, size.height_map, size.base_map, size.gap_map, side)
}

pub const FORTIFIED_MERLON_PX: f64 = 15.0;
pub const FORTIFIED_CRENEL_PX: f64 = 15.0;
pub const FORTIFIED_HEIGHT_PX: f64 = 11.0;
pub const FORTIFIED_MIN_PX: f64 = 1.5;

pub fn castellated_path(
    path: &[P],
    merlon_map: f64,
    crenel_map: f64,
    height_map: f64,
    side: Option<f64>,
) -> Line {
    if path.len() < 2 || merlon_map <= 0.0 {
        return path.to_vec();
    }
    let mut out = vec![path[0]];
    for run in split_at_corners(path) {
        out.extend(along_run(&run, merlon_map, crenel_map, &|left, right| {
            let sign = side.unwrap_or_else(|| up_sign(left.dir));
            let ln = [-left.dir[1] * sign, left.dir[0] * sign];
            let rn = [-right.dir[1] * sign, right.dir[0] * sign];
            vec![
                left.point,
                [
                    left.point[0] + ln[0] * height_map,
                    left.point[1] + ln[1] * height_map,
                ],
                [
                    right.point[0] + rn[0] * height_map,
                    right.point[1] + rn[1] * height_map,
                ],
                right.point,
            ]
        }));
    }
    out
}

pub fn fortified_ring(ring: &[P], resolution: f64) -> Line {
    let scale = decoration_scale_with(
        ring,
        true,
        resolution,
        FORTIFIED_HEIGHT_PX,
        FORTIFIED_MERLON_PX,
        FORTIFIED_MIN_PX,
    );
    if scale <= 0.0 {
        return ring.to_vec();
    }
    castellated_path(
        ring,
        FORTIFIED_MERLON_PX * scale * resolution,
        FORTIFIED_CRENEL_PX * scale * resolution,
        FORTIFIED_HEIGHT_PX * scale * resolution,
        Some(if ring_is_clockwise(ring) { 1.0 } else { -1.0 }),
    )
}

const MAX_MITER: f64 = 4.0;

pub fn parallel_path(path: &[P], d: f64) -> Line {
    if d == 0.0 || d.is_nan() || path.len() < 2 {
        return path.to_vec();
    }
    let normals: Line = path
        .windows(2)
        .map(|pair| {
            let (dx, dy) = (pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
            let len = js::truthy_or(Some(hypot(dx, dy)), 1.0);
            [-dy / len, dx / len]
        })
        .collect();
    path.iter()
        .enumerate()
        .map(|(i, p)| {
            let a = normals[i.saturating_sub(1)];
            let b = normals[i.min(normals.len() - 1)];
            let (mx, my) = (a[0] + b[0], a[1] + b[1]);
            let m = hypot(mx, my);
            if m < 1e-9 {
                return [p[0] + a[0] * d, p[1] + a[1] * d];
            }
            let miter = (2.0 / m).min(MAX_MITER);
            [p[0] + (mx / m) * d * miter, p[1] + (my / m) * d * miter]
        })
        .collect()
}

pub fn walk_path(path: &[P], dist: f64) -> Option<Located> {
    let mut acc = 0.0;
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let seg = segment_length(a, b);
        if seg == 0.0 {
            continue;
        }
        if acc + seg >= dist {
            return Some(Located {
                point: lerp(a, b, (dist - acc) / seg),
                dir: [(b[0] - a[0]) / seg, (b[1] - a[1]) / seg],
            });
        }
        acc += seg;
    }
    None
}

pub fn projected_mid_segment(coords: &[P]) -> (usize, f64) {
    let (Some(&start), Some(&end)) = (coords.first(), coords.last()) else {
        return (0, 0.5);
    };
    let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
    let len = hypot(dx, dy);
    if len == 0.0 {
        return (0, 0.5);
    }
    let projected: Vec<f64> = coords
        .iter()
        .map(|[x, y]| ((x - start[0]) * dx + (y - start[1]) * dy) / len)
        .collect();
    let min = projected.iter().copied().fold(f64::INFINITY, f64::min);
    let max = projected.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = max - min;
    let normalized: Vec<f64> = projected
        .iter()
        .map(|d| if span == 0.0 { 0.0 } else { (d - min) / span })
        .collect();
    let index = normalized
        .windows(2)
        .position(|pair| pair[0] <= 0.5 && pair[1] >= 0.5)
        .unwrap_or(0);
    let denom = normalized[index + 1] - normalized[index];
    (
        index,
        if denom == 0.0 {
            0.5
        } else {
            (0.5 - normalized[index]) / denom
        },
    )
}

pub const WAVE_WAVELENGTH_PX: f64 = 15.0;
pub const WAVE_AMPLITUDE_PX: f64 = 8.0;
pub const LINE_OF_CONTACT_OFFSET_PX: f64 = 16.0;
const WAVE_STEPS: usize = 12;

pub fn offset_path(path: &[P], side_sign: f64, offset_map: f64) -> Line {
    if offset_map == 0.0 || offset_map.is_nan() || path.len() < 2 {
        return path.to_vec();
    }
    let total = path_length(path);
    if total == 0.0 {
        return path.to_vec();
    }
    let mut traveled = 0.0;
    path.iter()
        .enumerate()
        .map(|(i, point)| {
            if i > 0 {
                traveled += segment_length(path[i - 1], *point);
            }
            let dir = path_point_at(path, traveled.min(total)).dir;
            [
                point[0] - dir[1] * side_sign * offset_map,
                point[1] + dir[0] * side_sign * offset_map,
            ]
        })
        .collect()
}

pub fn wave_path(
    path: &[P],
    wavelength_map: f64,
    amplitude_map: f64,
    side_sign: f64,
    offset_map: f64,
) -> Line {
    let total = path_length(path);
    if path.len() < 2 || wavelength_map <= 0.0 || total == 0.0 {
        return offset_path(path, side_sign, offset_map);
    }
    let count = js::round(total / wavelength_map).clamp(1.0, MAX_RUN_ITEMS);
    let wavelength = total / count;
    let shifted = |at: Located| {
        let n = [-at.dir[1] * side_sign, at.dir[0] * side_sign];
        [
            at.point[0] + n[0] * offset_map,
            at.point[1] + n[1] * offset_map,
        ]
    };
    let mut out = Line::new();
    for i in 0..count as usize {
        let a = shifted(path_point_at(path, i as f64 * wavelength));
        let b = shifted(path_point_at(path, (i as f64 + 1.0) * wavelength));
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let chord = js::truthy_or(Some(hypot(dx, dy)), 1.0);
        let nx = -(dy / chord) * side_sign;
        let ny = (dx / chord) * side_sign;
        for step in 0..=WAVE_STEPS {
            if i > 0 && step == 0 {
                continue;
            }
            let t = step as f64 / WAVE_STEPS as f64;
            let bump = (PI * t).sin() * amplitude_map;
            out.push([a[0] + dx * t + nx * bump, a[1] + dy * t + ny * bump]);
        }
    }
    out
}

pub const SOLID_ARROWHEAD_PX: f64 = 15.0;
pub const SOLID_ARROWHEAD_HALF_ANGLE_DEG: f64 = 26.565;
pub const ARROWHEAD_MAX_SHARE: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadMeasure {
    Traversed,
    Reach,
}

pub fn screen_sized_arrow_head(
    ring: &[P],
    path: &[P],
    resolution: f64,
    measure: HeadMeasure,
) -> Option<Line> {
    let &[tip, left, right, ..] = ring else {
        return None;
    };
    let base_mid = [(left[0] + right[0]) / 2.0, (left[1] + right[1]) / 2.0];
    let current = hypot(tip[0] - base_mid[0], tip[1] - base_mid[1]);
    if current == 0.0 {
        return None;
    }
    let available_px = if path.len() >= 2 {
        let span = if measure == HeadMeasure::Reach {
            segment_length(path[0], path[path.len() - 1])
        } else {
            path_length(path)
        };
        span / resolution
    } else {
        f64::INFINITY
    };
    let wanted_px = SOLID_ARROWHEAD_PX.min(available_px * ARROWHEAD_MAX_SHARE);
    if wanted_px < DECORATION_MIN_PX {
        return None;
    }
    let factor = (wanted_px * resolution) / current;
    Some(
        ring.iter()
            .map(|p| {
                [
                    tip[0] + (p[0] - tip[0]) * factor,
                    tip[1] + (p[1] - tip[1]) * factor,
                ]
            })
            .collect(),
    )
}
