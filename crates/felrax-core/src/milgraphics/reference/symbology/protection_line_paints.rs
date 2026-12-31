use crate::milgraphics::reference::core::js::hypot;
use crate::milgraphics::reference::symbology::dash_fit::PLANNED_DASH_PX;
use crate::milgraphics::reference::symbology::decorations::{
    DECORATION_MIN_PX, Gap, Located, align_along, end_frame, end_mark_scale, offset_above,
    parallel_path, path_length, split_path_around_all, upright_rotation, walk_path,
};
use crate::milgraphics::reference::symbology::label_fit::label_gap_px;
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, identity_color_of, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{ENEMY, FONT, line_stroke};
use crate::milgraphics::reference::types::{
    Align, Baseline, Context, Feature, Geom, Line, P, Paint, Stroke,
};
use std::f64::consts::PI;

const MINE_CLUSTER_RING_RATIO: f64 = 1.15;
const MINE_CLUSTER_RING_GAP_PX: f64 = 10.0;
const CIRCLED_STATUS_DASH_PX: [f64; 4] = [18.0, 6.0, 3.0, 6.0];
const MINELINE_LABEL_GAP_PX: f64 = 10.0;
const MINE_GLYPH_GAP_PX: f64 = 10.0;
const MINE_EXTENT: f64 = 1.0;
const MINELINE_MINE_PX: f64 = 18.0;
const MINELINE_MINE_SHARE: f64 = 0.07;
const MAX_MINES: f64 = 200_000.0;
const STATIC_MINEFIELD_MINE_PX: f64 = 10.0;
const STATIC_MINEFIELD_HALF_HEIGHT: f64 = 2.2;
const STATIC_MINEFIELD_PITCH: f64 = 4.4;
const STATIC_MINEFIELD_MARGIN: f64 = 2.2;
const STATIC_MINEFIELD_CLEARANCE: f64 = 0.5;
const TRIP_WIRE_LETTER_GAP_PX: f64 = 4.0;
const RAFT_HALF_ANGLE_DEG: f64 = 38.0;
const RAFT_BARB_PX: f64 = 30.0;
const FORTIFIED_POSITION_LEG_PX: f64 = 48.0;

fn drawn_path(feature: &Feature) -> Option<&Line> {
    feature.geometry.as_line().filter(|path| path.len() >= 2)
}

fn mine_pitch(radius: f64, gap: f64) -> f64 {
    (MINE_EXTENT + MINE_EXTENT) * radius + gap
}

fn mine_disc(at: P, radius: f64, stroke: &Stroke) -> Paint {
    let ring = (0..=24)
        .map(|step| {
            let t = (f64::from(step * 15) * PI) / 180.0;
            [at[0] + t.cos() * radius, at[1] + t.sin() * radius]
        })
        .collect();
    Paint::stroke(Geom::LineString(ring), stroke.clone())
}

fn mines_along(path: &[P], lead: f64, pitch: f64, count: f64) -> Vec<(f64, Located)> {
    if count.is_nan() || !(1.0..=MAX_MINES).contains(&count) {
        return Vec::new();
    }
    (0..count as usize)
        .filter_map(|i| {
            let along = lead + i as f64 * pitch;
            walk_path(path, along).map(|at| (along, at))
        })
        .collect()
}

fn mineline_mines(path: &[P], resolution: f64) -> (Vec<(f64, Located)>, f64) {
    let total = path_length(path);
    let scale = (((total / resolution) * MINELINE_MINE_SHARE) / MINELINE_MINE_PX).clamp(0.0, 1.0);
    if MINELINE_MINE_PX * scale < DECORATION_MIN_PX {
        return (Vec::new(), 0.0);
    }
    let radius = (MINELINE_MINE_PX * scale * resolution) / 2.0;
    let pitch = mine_pitch(radius, MINE_GLYPH_GAP_PX * resolution);
    let count = (total / pitch).floor();
    let lead = (total - (count - 1.0) * pitch) / 2.0;
    (mines_along(path, lead, pitch, count), radius)
}

fn enemy_beyond_ends(feature: &Feature, context: &Context, path: &[P]) -> Vec<Paint> {
    if !feature.props.hostile {
        return Vec::new();
    }
    let scale = scale_of(feature, context);
    let gap = label_gap_px(MINELINE_LABEL_GAP_PX, scale) * context.resolution;
    let (start, after_start) = (path[0], path[1]);
    let (end, before_end) = (path[path.len() - 1], path[path.len() - 2]);
    [
        (after_start, start, start, after_start, Align::Right),
        (before_end, end, before_end, end, Align::Left),
    ]
    .map(|(from, to, a, b, align)| {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let length = hypot(dx, dy);
        let length = if length == 0.0 { 1.0 } else { length };
        let at = [to[0] + (dx / length) * gap, to[1] + (dy / length) * gap];
        let mut paint = centered_label(at, ENEMY, FONT, scale, Some(upright_rotation(a, b)));
        if let Some(text) = &mut paint.text {
            text.align = Some(align_along(align, a, b));
        }
        paint
    })
    .to_vec()
}

pub fn mineline_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = drawn_path(feature) else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let (mines, radius) = mineline_mines(path, context.resolution);
    let gaps: Vec<Gap> = mines
        .iter()
        .map(|&(at, _)| Gap {
            at,
            half_gap: MINE_EXTENT * radius,
        })
        .collect();
    let runs = if gaps.is_empty() {
        vec![path.clone()]
    } else {
        split_path_around_all(path, &gaps)
    };
    let mut paints = vec![Paint::stroke(Geom::MultiLineString(runs), stroke.clone())];
    paints.extend(
        mines
            .iter()
            .map(|(_, mine)| mine_disc(mine.point, radius, &stroke)),
    );
    paints.extend(enemy_beyond_ends(feature, context, path));
    paints
}

pub fn minefield_static_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = drawn_path(feature) else {
        return Vec::new();
    };
    let resolution = context.resolution;
    let total = path_length(path);
    if total.is_nan() || total <= 0.0 {
        return Vec::new();
    }
    let full_px = 2.0 * STATIC_MINEFIELD_MARGIN * STATIC_MINEFIELD_MINE_PX;
    let scale = (total / resolution / full_px).min(1.0);
    let radius = STATIC_MINEFIELD_MINE_PX * scale * resolution;
    let half_height = STATIC_MINEFIELD_HALF_HEIGHT
        .max((MINE_EXTENT + MINE_EXTENT) / 2.0 + STATIC_MINEFIELD_CLEARANCE)
        * radius;
    let mut frame = parallel_path(path, half_height);
    let first = frame[0];
    frame.extend(parallel_path(path, -half_height).into_iter().rev());
    frame.push(first);
    let stroke = line_stroke(line_color_of(feature));
    let mut paints = vec![Paint::stroke(Geom::LineString(frame), stroke.clone())];
    if 2.0 * radius >= DECORATION_MIN_PX * resolution {
        let pitch = (STATIC_MINEFIELD_PITCH * radius)
            .max(mine_pitch(radius, MINE_GLYPH_GAP_PX * resolution * scale));
        let margin = STATIC_MINEFIELD_MARGIN * radius;
        let count = if total >= 2.0 * margin {
            ((total - 2.0 * margin) / pitch + 1e-9).floor() + 1.0
        } else {
            1.0
        };
        let lead = (total - (count - 1.0) * pitch) / 2.0;
        paints.extend(
            mines_along(path, lead, pitch, count)
                .iter()
                .map(|(_, mine)| mine_disc(mine.point, radius, &stroke)),
        );
    }
    paints.extend(enemy_beyond_ends(feature, context, path));
    paints
}

pub fn mine_cluster_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(parts) = feature.geometry.as_lines() else {
        return Vec::new();
    };
    let mut paints = vec![Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature)).dashed(&PLANNED_DASH_PX),
    )];
    if feature.props.planned
        && let [chord, dome, ..] = parts.as_slice()
        && let Some(ring) = dome_ring(chord, dome, context.resolution)
    {
        paints.push(Paint::stroke(
            Geom::LineString(ring),
            line_stroke(identity_color_of(feature)).dashed(&CIRCLED_STATUS_DASH_PX),
        ));
    }
    paints
}

fn dome_ring(chord: &Line, dome: &Line, resolution: f64) -> Option<Line> {
    let [c0, c1, ..] = chord.as_slice() else {
        return None;
    };
    let middle = [(c0[0] + c1[0]) / 2.0, (c0[1] + c1[1]) / 2.0];
    let tightest = dome
        .iter()
        .map(|p| hypot(p[0] - middle[0], p[1] - middle[1]))
        .fold(f64::INFINITY, f64::min);
    if dome.len() < 2 || tightest <= 0.0 {
        return None;
    }
    let push =
        MINE_CLUSTER_RING_RATIO.max(1.0 + (MINE_CLUSTER_RING_GAP_PX * resolution) / tightest);
    let mut ring: Line = dome
        .iter()
        .map(|p| {
            [
                middle[0] + (p[0] - middle[0]) * push,
                middle[1] + (p[1] - middle[1]) * push,
            ]
        })
        .collect();
    let (dx, dy) = (c1[0] - c0[0], c1[1] - c0[1]);
    let length = hypot(dx, dy);
    let length = if length == 0.0 { 1.0 } else { length };
    let u = [dx / length, dy / length];
    let far: Line = ring
        .iter()
        .rev()
        .skip(1)
        .map(|p| {
            let (dx, dy) = (p[0] - middle[0], p[1] - middle[1]);
            let along = dx * u[0] + dy * u[1];
            let across = dx * -u[1] + dy * u[0];
            [
                middle[0] + along * u[0] + across * u[1],
                middle[1] + along * u[1] - across * u[0],
            ]
        })
        .collect();
    ring.extend(far);
    Some(ring)
}

pub fn trip_wire_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = drawn_path(feature) else {
        return Vec::new();
    };
    let (a, b) = (path[0], path[path.len() - 1]);
    let scale = scale_of(feature, context);
    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let gap_px = label_gap_px(TRIP_WIRE_LETTER_GAP_PX, scale);
    let mut letter = centered_label(
        offset_above(middle, a, b, context.resolution, gap_px),
        "t",
        FONT,
        scale,
        Some(upright_rotation(a, b)),
    );
    let color = identity_color_of(feature);
    if let Some(text) = &mut letter.text {
        text.baseline = Some(Baseline::Bottom);
        text.fill = color;
    }
    vec![
        Paint::stroke(Geom::LineString(vec![a, b]), line_stroke(color)),
        letter,
    ]
}

pub fn raft_site_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = drawn_path(feature) else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let mut paints = vec![Paint::stroke(feature.geometry.clone(), stroke.clone())];
    let scale = end_mark_scale(path, context.arrowhead_resolution, RAFT_BARB_PX);
    if scale <= 0.0 {
        return paints;
    }
    let size = RAFT_BARB_PX * scale * context.arrowhead_resolution;
    let spread = ((RAFT_HALF_ANGLE_DEG * PI) / 180.0).tan();
    let barbs: Vec<Line> = [true, false]
        .into_iter()
        .filter_map(|at_start| end_frame(path, at_start))
        .flat_map(|frame| {
            [-1.0, 1.0].map(|side| {
                let reach = |axis: usize| {
                    frame.origin[axis] + (-frame.u[axis] - frame.v[axis] * spread * side) * size
                };
                vec![frame.origin, [reach(0), reach(1)]]
            })
        })
        .collect();
    if !barbs.is_empty() {
        paints.push(Paint::stroke(Geom::MultiLineString(barbs), stroke));
    }
    paints
}

pub fn fortified_position_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = drawn_path(feature) else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let scale = end_mark_scale(path, context.resolution, FORTIFIED_POSITION_LEG_PX);
    let depth = FORTIFIED_POSITION_LEG_PX * scale * context.resolution;
    let leg = |at_start: bool, sign: f64| {
        end_frame(path, at_start).map(|frame| {
            [
                frame.origin[0] - frame.v[0] * depth * sign,
                frame.origin[1] - frame.v[1] * depth * sign,
            ]
        })
    };
    let geometry = match (leg(true, 1.0), leg(false, -1.0)) {
        (Some(start), Some(end)) if scale > 0.0 => {
            let mut line = vec![start];
            line.extend_from_slice(path);
            line.push(end);
            Geom::LineString(line)
        }
        _ => feature.geometry.clone(),
    };
    vec![Paint::stroke(geometry, stroke)]
}
