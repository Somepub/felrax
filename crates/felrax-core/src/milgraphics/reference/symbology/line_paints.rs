use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::curved_text::{PathAlign, text_on_path};
use crate::milgraphics::reference::symbology::dash_fit::stroke_parts;
use crate::milgraphics::reference::symbology::decorations::{
    cut_gap_along_path, lerp, path_length, segment_length, split_at_corners, text_width,
};
use crate::milgraphics::reference::symbology::label_fit::label_gap_px;
use crate::milgraphics::reference::symbology::paint_functions::{
    full_label, label_text, legible_designation, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{ENEMY, FONT, line_stroke};
use crate::milgraphics::reference::types::{Context, Feature, Geom, Line, P, Paint, Text};

const LABEL_CLEARANCE_PX: f64 = 10.0;
const ENEMY_GAP_PX: f64 = 36.0;
const TEXT_BREAK_PAD_PX: f64 = 4.0;

fn locate_along(path: &[P], distance: f64) -> (usize, f64) {
    let mut left = distance.max(0.0);
    let last = path.len().saturating_sub(2);
    for (i, pair) in path.windows(2).enumerate() {
        let length = segment_length(pair[0], pair[1]);
        if left <= length || i == last {
            let t = if length == 0.0 {
                0.0
            } else {
                (left / length).min(1.0)
            };
            return (i, t);
        }
        left -= length;
    }
    (last, 0.0)
}

fn shaft_outside_bowtie(geometry: &Geom, left: &[P], right: &[P]) -> Geom {
    let runs = geometry.line_work();
    if runs.is_empty() {
        return geometry.clone();
    }
    let base_mid = |ring: &[P]| {
        [
            (ring[0][0] + ring[1][0]) / 2.0,
            (ring[0][1] + ring[1][1]) / 2.0,
        ]
    };
    let (a, b) = (base_mid(left), base_mid(right));
    let length = segment_length(a, b);
    if length == 0.0 {
        return geometry.clone();
    }
    let (ux, uy) = ((b[0] - a[0]) / length, (b[1] - a[1]) / length);
    let tolerance = length * 1e-3;
    let along = |p: P| ((p[0] - a[0]) * ux + (p[1] - a[1]) * uy) / length;
    let across = |p: P| ((p[0] - a[0]) * uy - (p[1] - a[1]) * ux).abs();
    let hidden = |from: P, to: P| {
        let middle = along([(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0]);
        across(from) <= tolerance && across(to) <= tolerance && middle > 1e-9 && middle < 1.0 - 1e-9
    };
    let mut out: Vec<Line> = Vec::new();
    for run in &runs {
        let mut current = Line::new();
        for pair in run.windows(2) {
            let (p, q) = (pair[0], pair[1]);
            let (tp, tq) = (along(p), along(q));
            let mut stops: Vec<f64> = [0.0, 1.0]
                .into_iter()
                .filter(|t| (tp - t) * (tq - t) < 0.0)
                .map(|t| (t - tp) / (tq - tp))
                .collect();
            stops.sort_by(f64::total_cmp);
            stops.insert(0, 0.0);
            stops.push(1.0);
            for stop in stops.windows(2) {
                let (from, to) = (lerp(p, q, stop[0]), lerp(p, q, stop[1]));
                if hidden(from, to) {
                    out.push(std::mem::take(&mut current));
                    continue;
                }
                if current.is_empty() {
                    current.push(from);
                }
                current.push(to);
            }
        }
        out.push(current);
    }
    out.retain(|run| run.len() > 1);
    if out.len() == 1 {
        Geom::LineString(out.remove(0))
    } else {
        Geom::MultiLineString(out)
    }
}

pub fn direction_arrow_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let mut paints = arrow_with_shaft(name, feature, context);
    if name == Name::AviationDirectionOfAttack
        && let Some([_, _, left, right, ..]) = feature.geometry.as_lines().map(Vec::as_slice)
        && left.len() >= 3
        && right.len() >= 3
        && let Some(shaft) = paints.first_mut()
    {
        shaft.geometry = shaft_outside_bowtie(&shaft.geometry, left, right);
    }
    paints
}

fn arrow_with_shaft(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some([base, rest @ ..]) = feature.geometry.as_lines().map(Vec::as_slice) else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let mut paints = vec![Paint::stroke(
        Geom::LineString(base.clone()),
        stroke.clone(),
    )];
    paints.extend(stroke_parts(name, rest, &stroke, 1));
    let (&[.., p1, p2], Some(&[left_wing, _, right_wing, ..])) =
        (base.as_slice(), rest.first().map(Vec::as_slice))
    else {
        return paints;
    };
    let length = segment_length(p1, p2);
    let name_text = full_label(name, feature.designation());
    let hostile = feature.props.hostile;
    if length == 0.0 || (name_text.is_empty() && !hostile) {
        return paints;
    }
    let (ux, uy) = ((p2[0] - p1[0]) / length, (p2[1] - p1[1]) / length);
    let resolution = context.resolution;
    let scale = scale_of(feature, context);
    let clearance = label_gap_px(LABEL_CLEARANCE_PX, scale) * resolution;
    let behind_head = [
        (left_wing[0] + right_wing[0]) / 2.0 - ux * clearance,
        (left_wing[1] + right_wing[1]) / 2.0 - uy * clearance,
    ];
    let total = path_length(base);
    let mut texts = vec![(name_text, scale)];
    if hostile {
        let full = format!("{ENEMY} {}", texts[0].0).trim_end().to_owned();
        let shown = legible_designation(full.clone(), ENEMY, scale, FONT, total / resolution);
        if shown.0 == full {
            texts.push((ENEMY.to_owned(), scale));
        } else {
            texts = vec![shown];
        }
    }
    let enemy_behind_name = texts.len() == 2;
    let mut back_px = 0.0;
    let mut placed = Vec::new();
    for (i, (text, scale)) in texts.into_iter().enumerate() {
        if i > 0 {
            back_px += label_gap_px(ENEMY_GAP_PX, scale);
        }
        let width_px = if text.is_empty() {
            0.0
        } else {
            text_width(&text, FONT, scale)
        };
        if width_px > 0.0 {
            placed.push((text, scale, back_px, width_px));
        }
        back_px += width_px;
    }
    let natural_from_end = (p2[0] - behind_head[0]) * ux + (p2[1] - behind_head[1]) * uy;
    let center = total - natural_from_end - (back_px * resolution) / 2.0;
    let from_end = total - center - (back_px * resolution) / 2.0;
    let pad = label_gap_px(TEXT_BREAK_PAD_PX, scale) * resolution;
    let cut = |path: &[P], back_px: f64, width_px: f64| {
        let middle = path_length(path) - from_end - (back_px + width_px / 2.0) * resolution;
        let (index, t) = locate_along(path, middle);
        cut_gap_along_path(path, index, t, (width_px * resolution) / 2.0 + pad)
    };
    for (text, scale, back_px, _) in &placed {
        let spec = Text {
            scale: Some(*scale),
            ..label_text(text.clone(), FONT)
        };
        paints.extend(text_on_path(
            base,
            total - from_end - back_px * resolution,
            PathAlign::End,
            &spec,
            context,
        ));
    }
    let Some(((_, _, back_px, width_px), nearer)) = placed.split_last() else {
        return paints;
    };
    let last = cut(base, *back_px, *width_px);
    let outline = if enemy_behind_name {
        let mut outline = split_at_corners(&last.before);
        match nearer {
            [(_, _, _, width_px), ..] => outline.extend(cut(&last.after, 0.0, *width_px).outline),
            [] => outline.push(last.after),
        }
        outline.retain(|run| run.len() > 1 && path_length(run) > 0.0);
        outline
    } else {
        last.outline
    };
    paints[0].geometry = Geom::MultiLineString(outline);
    paints
}
