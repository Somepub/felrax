use crate::milgraphics::reference::core::js::hypot;
use crate::milgraphics::reference::symbology::decorations::{lerp, segment_length};
use crate::milgraphics::reference::symbology::style::measure_text;
use crate::milgraphics::reference::types::{Align, Baseline, Color, Context, P, Paint, Text};

struct Walk<'a> {
    points: &'a [P],
    distances: Vec<f64>,
    length: f64,
}

fn walk(points: &[P]) -> Walk<'_> {
    let mut distances = vec![0.0];
    for pair in points.windows(2) {
        distances.push(distances[distances.len() - 1] + segment_length(pair[0], pair[1]));
    }
    Walk {
        points,
        length: distances[distances.len() - 1],
        distances,
    }
}

fn segment_at(walk: &Walk<'_>, s: f64) -> usize {
    walk.distances
        .iter()
        .skip(1)
        .position(|&distance| s <= distance)
        .unwrap_or(walk.distances.len().saturating_sub(2))
}

fn point_at(walk: &Walk<'_>, s: f64) -> P {
    let clamped = s.min(walk.length).max(0.0);
    let i = segment_at(walk, clamped);
    let span = walk.distances[i + 1] - walk.distances[i];
    let t = if span == 0.0 {
        0.0
    } else {
        (clamped - walk.distances[i]) / span
    };
    lerp(walk.points[i], walk.points[i + 1], t)
}

pub fn distance_along_path(path: &[P], p: P) -> f64 {
    let walk = walk(path);
    let mut best = 0.0;
    let mut best_distance = f64::INFINITY;
    for (i, pair) in path.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let squared = dx * dx + dy * dy;
        let t = if squared == 0.0 {
            0.0
        } else {
            (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / squared).clamp(0.0, 1.0)
        };
        let d = hypot(p[0] - a[0] - t * dx, p[1] - a[1] - t * dy);
        if d < best_distance {
            best_distance = d;
            best = walk.distances[i] + t * squared.sqrt();
        }
    }
    best
}

fn reads_along_path(start: P, end: P) -> bool {
    let dx = end[0] - start[0];
    dx > 0.0 || (dx == 0.0 && end[1] >= start[1])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathAlign {
    Center,
    End,
}

pub fn text_along_path(
    path: &[P],
    at: f64,
    align: PathAlign,
    spec: &Text,
    context: &Context,
) -> Option<Vec<Paint>> {
    if path.len() < 2 || spec.text.is_empty() {
        return None;
    }
    let walk = walk(path);
    if walk.length == 0.0 {
        return None;
    }
    let stated = spec.scale.unwrap_or(1.0);
    let glyphs: Vec<String> = spec.text.chars().map(String::from).collect();
    let widths: Vec<f64> = glyphs
        .iter()
        .map(|glyph| measure_text(glyph, spec.font) * context.resolution)
        .collect();
    let natural = widths.iter().fold(0.0, |sum, width| sum + width);
    if natural <= 0.0 {
        return None;
    }
    let scale = if natural * stated > walk.length {
        walk.length / natural
    } else {
        stated
    };
    let total = natural * scale;
    let wanted = match align {
        PathAlign::End => at - total,
        PathAlign::Center => at - total / 2.0,
    };
    let start = wanted.min(walk.length - total).max(0.0);
    let end = start + total;
    if start == wanted && scale == stated && segment_at(&walk, start) == segment_at(&walk, end) {
        return None;
    }
    let forward = reads_along_path(point_at(&walk, start), point_at(&walk, end));
    let mut offset = 0.0;
    let mut halos = Vec::new();
    let mut letters = Vec::new();
    for (glyph, natural) in glyphs.into_iter().zip(widths) {
        let width = natural * scale;
        let middle = if forward {
            start + offset + width / 2.0
        } else {
            end - offset - width / 2.0
        };
        offset += width;
        if glyph.trim().is_empty() {
            continue;
        }
        let a = point_at(&walk, middle - width / 2.0);
        let b = point_at(&walk, middle + width / 2.0);
        let (dx, dy) = if forward {
            (b[0] - a[0], b[1] - a[1])
        } else {
            (a[0] - b[0], a[1] - b[1])
        };
        let letter = Text {
            text: glyph.into(),
            scale: Some(scale),
            rotation: Some(-dy.atan2(dx)),
            align: Some(Align::Center),
            baseline: Some(Baseline::Middle),
            glyph: true,
            ..spec.clone()
        };
        let at = point_at(&walk, middle);
        if spec.halo.is_some() {
            halos.push(Paint::text(
                at,
                Text {
                    fill: Color::rgba(0, 0, 0, 0.0),
                    ..letter.clone()
                },
            ));
        }
        letters.push(Paint::text(
            at,
            Text {
                halo: None,
                ..letter
            },
        ));
    }
    halos.extend(letters);
    Some(halos)
}

pub fn text_on_path(
    path: &[P],
    at: f64,
    align: PathAlign,
    spec: &Text,
    context: &Context,
) -> Vec<Paint> {
    if path.len() < 2 {
        return Vec::new();
    }
    if let Some(bent) = text_along_path(path, at, align, spec, context) {
        return bent;
    }
    let walk = walk(path);
    let s = at.min(walk.length).max(0.0);
    let i = segment_at(&walk, s);
    let (a, b) = (path[i], path[i + 1]);
    let forward = reads_along_path(a, b);
    let (dx, dy) = if forward {
        (b[0] - a[0], b[1] - a[1])
    } else {
        (a[0] - b[0], a[1] - b[1])
    };
    let text_align = match align {
        PathAlign::Center => Align::Center,
        PathAlign::End if forward => Align::Right,
        _ => Align::Left,
    };
    vec![Paint::text(
        point_at(&walk, s),
        Text {
            rotation: Some(-dy.atan2(dx)),
            align: Some(text_align),
            baseline: Some(Baseline::Middle),
            ..spec.clone()
        },
    )]
}
