use crate::milgraphics::reference::core::js::hypot;
use crate::milgraphics::reference::symbology::decorations::{
    center_segment_index, cut_gap_along_path, end_frame, end_mark_scale, gap_fits, offset_above,
    path_length, run_vector, segment_length, text_width, upright_rotation, walk_path,
};
use crate::milgraphics::reference::symbology::echelon_paints::EchelonRun;
use crate::milgraphics::reference::symbology::label_fit::label_gap_px;
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{FONT, line_stroke};
use crate::milgraphics::reference::types::{
    Baseline, Context, Echelon, Feature, Geom, Line, P, Paint,
};
use std::f64::consts::PI;

const STAR_RADIUS_PX: f64 = 34.0;
const STAR_TEXT_PADDING_PX: f64 = 5.0;

fn star_inner_ratio() -> f64 {
    (PI / 10.0).sin() / ((7.0 * PI) / 10.0).sin()
}

fn star_ring(at: P, radius: f64) -> Line {
    let mut ring: Line = (0..10)
        .map(|i| {
            let reach = if i % 2 == 0 {
                radius
            } else {
                radius * star_inner_ratio()
            };
            let angle = PI / 2.0 + (f64::from(i) * PI) / 5.0;
            [at[0] + angle.cos() * reach, at[1] + angle.sin() * reach]
        })
        .collect();
    ring.push(ring[0]);
    ring
}

fn star_exit_ratio(direction: P) -> f64 {
    let mut best = 0.0;
    for pair in star_ring([0.0, 0.0], 1.0).windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let denom = direction[0] * ey - direction[1] * ex;
        if denom == 0.0 {
            continue;
        }
        let t = (a[0] * ey - a[1] * ex) / denom;
        let s = (a[0] * direction[1] - a[1] * direction[0]) / denom;
        if t > best && (0.0..=1.0).contains(&s) {
            best = t;
        }
    }
    best
}

fn unit(from: P, to: P) -> Option<P> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = hypot(dx, dy);
    (length != 0.0).then(|| [dx / length, dy / length])
}

fn path_between_stars(path: &[P], radius: f64) -> Option<Line> {
    let last = path.len() - 1;
    let (Some(out), Some(back)) = (unit(path[0], path[1]), unit(path[last], path[last - 1])) else {
        return Some(path.to_vec());
    };
    let from_start = star_exit_ratio(out) * radius;
    let until = path_length(path) - star_exit_ratio(back) * radius;
    if until <= from_start {
        return None;
    }
    let start = walk_path(path, from_start)?.point;
    let end = walk_path(path, until)?.point;
    let mut between = vec![start];
    let mut walked = 0.0;
    for pair in path.windows(2) {
        walked += segment_length(pair[0], pair[1]);
        if walked > from_start && walked < until {
            between.push(pair[1]);
        }
    }
    between.push(end);
    Some(between)
}

pub fn decision_line_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = feature.geometry.as_line().filter(|path| path.len() >= 2) else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let text = feature.designation().trim();
    let text_scale = scale_of(feature, context);
    let needed_px = if text.is_empty() {
        0.0
    } else {
        (text_width(text, FONT, text_scale) / 2.0 + STAR_TEXT_PADDING_PX) / star_inner_ratio()
    };
    let radius_px = STAR_RADIUS_PX.max(needed_px);
    let scale = end_mark_scale(path, context.resolution, radius_px);
    if scale <= 0.0 {
        return vec![Paint::stroke(Geom::LineString(path.clone()), stroke)];
    }
    let radius = radius_px * scale * context.resolution;
    let mut paints = Vec::new();
    if let Some(between) = path_between_stars(path, radius) {
        paints.push(Paint::stroke(Geom::LineString(between), stroke.clone()));
    }
    for at in [path[0], path[path.len() - 1]] {
        paints.push(Paint::stroke(
            Geom::LineString(star_ring(at, radius)),
            stroke.clone(),
        ));
        if !text.is_empty() {
            paints.push(centered_label(at, text.to_owned(), FONT, text_scale, None));
        }
    }
    paints
}

const FORK_ARM_PX: f64 = 34.0;
const FORK_HALF_ANGLE_DEG: f64 = 30.0;
const ECHELON_GAP_PX: f64 = 8.0;
const CORRIDOR_LABEL_GAP_PX: f64 = 12.0;

fn fork_arms(path: &[P], resolution: f64) -> Vec<Line> {
    let scale = end_mark_scale(path, resolution, FORK_ARM_PX);
    if scale <= 0.0 {
        return Vec::new();
    }
    let arm = FORK_ARM_PX * scale * resolution;
    let spread = ((FORK_HALF_ANGLE_DEG * PI) / 180.0).tan();
    [true, false]
        .into_iter()
        .filter_map(|at_start| end_frame(path, at_start))
        .flat_map(|frame| {
            [-1.0, 1.0].map(|side| {
                let reach = |axis: usize| {
                    frame.origin[axis] - (frame.u[axis] - frame.v[axis] * spread * side) * arm
                };
                vec![frame.origin, [reach(0), reach(1)]]
            })
        })
        .collect()
}

fn corridor_label(
    text: &str,
    before: &[P],
    after: &[P],
    mid: P,
    run: P,
    scale: f64,
    context: &Context,
) -> Paint {
    let length_px = |part: &[P]| path_length(part) / context.resolution;
    let leading = length_px(before);
    let part = if leading >= text_width(text, FONT, scale) || leading >= length_px(after) {
        before
    } else {
        after
    };
    let (anchor, dir) =
        walk_path(part, path_length(part) / 2.0).map_or((mid, run), |spot| (spot.point, spot.dir));
    let ahead = [anchor[0] + dir[0], anchor[1] + dir[1]];
    let mut paint = centered_label(
        offset_above(
            anchor,
            anchor,
            ahead,
            context.resolution,
            label_gap_px(CORRIDOR_LABEL_GAP_PX, scale),
        ),
        text.to_owned(),
        FONT,
        scale,
        Some(upright_rotation(anchor, ahead)),
    );
    if let Some(text) = &mut paint.text {
        text.baseline = Some(Baseline::Bottom);
    }
    paint
}

pub fn mobility_corridor_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = feature.geometry.as_line().filter(|path| path.len() >= 2) else {
        return Vec::new();
    };
    let color = line_color_of(feature);
    let stroke = line_stroke(color);
    let scale = scale_of(feature, context);
    let index = center_segment_index(path);
    let run = run_vector(path, index, 0.5, false);
    let glyph = EchelonRun {
        along: run,
        echelon: feature.props.echelon.or(Some(Echelon::Squad)),
        color,
        scale,
        resolution: context.resolution,
    };
    let half_gap = (glyph.width_px() / 2.0 + ECHELON_GAP_PX * scale) * context.resolution;
    let gapped = gap_fits(path, index, 0.5, half_gap, false);
    let cut = cut_gap_along_path(path, index, 0.5, if gapped { half_gap } else { 0.0 });
    let mut paints = vec![Paint::stroke(
        Geom::MultiLineString(cut.outline),
        stroke.clone(),
    )];
    paints.extend(glyph.marks(cut.center));
    let arms = fork_arms(path, context.resolution);
    if !arms.is_empty() {
        paints.push(Paint::stroke(Geom::MultiLineString(arms), stroke));
    }
    let text = feature.designation().trim();
    if !text.is_empty() {
        paints.push(corridor_label(
            text,
            &cut.before,
            &cut.after,
            cut.center,
            run,
            scale,
            context,
        ));
    }
    paints
}
