use crate::milgraphics::reference::core::js::hypot;
use crate::milgraphics::reference::symbology::decorations::{extent, segment_length, text_width};
use crate::milgraphics::reference::symbology::label_fit::{
    held_text_scale, label_gap_px, letter_in_gap_scale,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{BASE_FONT_SIZE_PX, FONT, line_stroke};
use crate::milgraphics::reference::types::{Context, Feature, Geom, Line, P, Paint, Painter};
use std::f64::consts::PI;

const NORTH: [f64; 1] = [PI / 2.0];
const EAST: [f64; 1] = [0.0];
const CARDINALS: [f64; 4] = [PI / 2.0, 0.0, -PI / 2.0, PI];
const GAP_PADDING_PX: f64 = 2.0;

pub fn ring_center(ring: &[P]) -> P {
    let (mut x, mut y) = (0.0, 0.0);
    for point in ring {
        x += point[0];
        y += point[1];
    }
    [x / ring.len() as f64, y / ring.len() as f64]
}

fn crossing_at(ring: &[P], center: P, angle: f64) -> Option<f64> {
    let (dy, dx) = angle.sin_cos();
    let mut traveled = 0.0;
    for pair in ring.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let length = hypot(ex, ey);
        let denom = dx * ey - dy * ex;
        if denom != 0.0 {
            let (rx, ry) = (a[0] - center[0], a[1] - center[1]);
            let t = (rx * ey - ry * ex) / denom;
            let u = (rx * dy - ry * dx) / denom;
            if t > 0.0 && (0.0..=1.0).contains(&u) {
                return Some(traveled + u * length);
            }
        }
        traveled += length;
    }
    None
}

fn along_ring(ring: &[P], distance: f64) -> Option<P> {
    let mut traveled = 0.0;
    for pair in ring.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = segment_length(a, b);
        if traveled + length >= distance && length > 0.0 {
            let u = (distance - traveled) / length;
            return Some([a[0] + u * (b[0] - a[0]), a[1] + u * (b[1] - a[1])]);
        }
        traveled += length;
    }
    None
}

pub fn ring_crossing_point(ring: &[P], center: P, angle: f64) -> Option<P> {
    along_ring(ring, crossing_at(ring, center, angle)?)
}

fn ring_with_breaks(ring: &[P], breaks: &[(f64, f64)]) -> Vec<Line> {
    let mut at = vec![0.0];
    for pair in ring.windows(2) {
        at.push(at[at.len() - 1] + segment_length(pair[0], pair[1]));
    }
    let total = at[at.len() - 1];
    let mut cuts: Vec<(f64, f64)> = breaks
        .iter()
        .map(|&(from, to)| (from.max(0.0), to.min(total)))
        .filter(|(from, to)| to >= from)
        .collect();
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut drawn = Vec::new();
    let mut cursor: f64 = 0.0;
    for (from, to) in cuts {
        if from > cursor {
            drawn.push((cursor, from));
        }
        cursor = cursor.max(to);
    }
    if cursor < total {
        drawn.push((cursor, total));
    }
    let point_at = |distance: f64, i: usize| {
        let span = at[i + 1] - at[i];
        let u = if span > 0.0 {
            (distance - at[i]) / span
        } else {
            0.0
        };
        let (a, b) = (ring[i], ring[i + 1]);
        [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]
    };
    let mut runs = Vec::new();
    let mut i = 0;
    for (from, to) in drawn {
        while i + 2 < at.len() && at[i + 1] < from {
            i += 1;
        }
        let mut run = vec![point_at(from, i)];
        while i + 2 < at.len() && at[i + 1] < to {
            i += 1;
            if at[i] > from {
                run.push(ring[i]);
            }
        }
        run.push(point_at(to, i));
        if to > from {
            runs.push(run);
        }
    }
    runs
}

fn outer_ring(feature: &Feature) -> Option<&Line> {
    feature
        .geometry
        .as_polygon()?
        .first()
        .filter(|ring| ring.len() >= 4)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BreakRule {
    Held,
    InGap,
}

fn break_text_scale(
    feature: &Feature,
    context: &Context,
    text: &str,
    ring: &[P],
    rule: BreakRule,
) -> f64 {
    let (min, max) = extent(ring);
    let ring_px = (max[0] - min[0]).max(max[1] - min[1]) / context.resolution;
    let fit = match rule {
        BreakRule::Held => held_text_scale,
        BreakRule::InGap => letter_in_gap_scale,
    };
    fit(
        scale_of(feature, context),
        text_width(text, FONT, 1.0),
        BASE_FONT_SIZE_PX,
        ring_px,
    )
}

fn broken_ring(
    ring: &[P],
    center: P,
    angles: &[f64],
    text: &str,
    scale: f64,
    context: &Context,
) -> Geom {
    let half = ((text_width(text, FONT, scale) + label_gap_px(GAP_PADDING_PX, scale) * 2.0) / 2.0)
        * context.resolution;
    let breaks: Vec<(f64, f64)> = angles
        .iter()
        .filter_map(|&angle| crossing_at(ring, center, angle))
        .map(|at| (at - half, at + half))
        .collect();
    Geom::MultiLineString(ring_with_breaks(ring, &breaks))
}

fn break_labels(
    ring: &[P],
    center: P,
    angles: &[f64],
    text: &str,
    scale: f64,
) -> impl Iterator<Item = Paint> {
    angles
        .iter()
        .filter_map(move |&angle| ring_crossing_point(ring, center, angle))
        .map(move |at| centered_label(at, text.to_owned(), FONT, scale, None))
}

fn held_break_outline(
    text: &str,
    angles: &[f64],
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let Some(ring) = outer_ring(feature) else {
        return Vec::new();
    };
    let scale = if text.is_empty() {
        0.0
    } else {
        break_text_scale(feature, context, text, ring, BreakRule::Held)
    };
    let geometry = if scale == 0.0 {
        Geom::LineString(ring.clone())
    } else {
        broken_ring(ring, ring_center(ring), angles, text, scale, context)
    };
    vec![Paint::stroke(geometry, line_stroke(line_color_of(feature)))]
}

fn held_break_labels(
    text: &str,
    angles: &[f64],
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let Some(ring) = feature.ring.as_ref().filter(|ring| ring.len() >= 4) else {
        return Vec::new();
    };
    if text.is_empty() {
        return Vec::new();
    }
    let scale = break_text_scale(feature, context, text, ring, BreakRule::Held);
    if scale == 0.0 {
        return Vec::new();
    }
    break_labels(ring, ring_center(ring), angles, text, scale).collect()
}

pub fn nested_zone_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some((lines, inner)) = feature
        .geometry
        .as_lines()
        .and_then(|lines| Some((lines, lines.first()?)))
    else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let scale = break_text_scale(feature, context, "2", inner, BreakRule::InGap);
    let center = ring_center(inner);
    let mut paints = Vec::new();
    for (ring, text) in lines.iter().zip(["1", "2"]) {
        if scale == 0.0 {
            paints.push(Paint::stroke(
                Geom::LineString(ring.clone()),
                stroke.clone(),
            ));
            continue;
        }
        paints.push(Paint::stroke(
            broken_ring(ring, center, &EAST, text, scale, context),
            stroke.clone(),
        ));
        paints.extend(break_labels(ring, center, &EAST, text, scale));
    }
    paints
}

pub fn cardinal_boundary_paint(label: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    held_break_outline(label, &CARDINALS, feature, context)
}

pub fn cardinal_label_paint(
    label: &'static str,
    base: Painter,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let mut paints = base(feature, context);
    paints.extend(held_break_labels(label, &CARDINALS, feature, context));
    paints
}

pub fn contour_line_boundary_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    held_break_outline(feature.designation().trim(), &NORTH, feature, context)
}

pub fn contour_line_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    held_break_labels(feature.designation().trim(), &NORTH, feature, context)
}
