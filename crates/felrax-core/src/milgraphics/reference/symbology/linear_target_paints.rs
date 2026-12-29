use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::{
    lerp, offset_above, offset_below, segment_length, upright_rotation,
};
use crate::milgraphics::reference::symbology::label_fit::label_gap_px;
use crate::milgraphics::reference::symbology::paint_functions::{
    full_label, label_text, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{FONT, line_stroke};
use crate::milgraphics::reference::types::{
    Align, Baseline, Context, Feature, Geom, Line, P, Paint, Text,
};

const BAR_HALF_PX: f64 = 14.0;
const LABEL_GAP_PX: f64 = 8.0;
const DESCENDER_COMPENSATE_PX: f64 = 4.0;

fn end_bar(at: P, from: P, to: P, half: f64) -> Line {
    let length = segment_length(from, to);
    let (px, py) = (-(to[1] - from[1]) / length, (to[0] - from[0]) / length);
    vec![
        [at[0] + px * half, at[1] + py * half],
        [at[0] - px * half, at[1] - py * half],
    ]
}

fn middle_of(path: &[P]) -> (usize, f64) {
    let lengths: Vec<f64> = path
        .windows(2)
        .map(|pair| segment_length(pair[0], pair[1]))
        .collect();
    let mut half = lengths.iter().fold(0.0, |sum, length| sum + length) / 2.0;
    let mut index = 0;
    while index + 1 < lengths.len() && half > lengths[index] {
        half -= lengths[index];
        index += 1;
    }
    (index, half / lengths[index])
}

fn linear_target_paints(
    feature: &Feature,
    context: &Context,
    name_label: String,
    below: Option<&'static str>,
) -> Vec<Paint> {
    let Some(coords) = feature.geometry.as_line() else {
        return Vec::new();
    };
    let mut path = coords.clone();
    path.dedup();
    let &[first, second, ..] = path.as_slice() else {
        return Vec::new();
    };
    let (last, before_last) = (path[path.len() - 1], path[path.len() - 2]);
    let bar_half = BAR_HALF_PX * feature.drawing_resolution.unwrap_or(context.resolution);
    let scale = scale_of(feature, context);
    let gap_px = label_gap_px(LABEL_GAP_PX, scale);
    let (index, t) = middle_of(&path);
    let (start, end) = (path[index], path[index + 1]);
    let center = lerp(start, end, t);
    let mut paints = vec![Paint::stroke(
        Geom::MultiLineString(vec![
            path,
            end_bar(first, first, second, bar_half),
            end_bar(last, before_last, last, bar_half),
        ]),
        line_stroke(line_color_of(feature)),
    )];
    let label = |at: P, text: Text, baseline: Baseline| {
        Paint::text(
            at,
            Text {
                rotation: Some(upright_rotation(start, end)),
                align: Some(Align::Center),
                baseline: Some(baseline),
                scale: Some(scale),
                ..text
            },
        )
    };
    if !name_label.is_empty() {
        paints.push(label(
            offset_above(center, start, end, context.resolution, gap_px),
            label_text(name_label, FONT),
            Baseline::Bottom,
        ));
    }
    if let Some(line) = below {
        let offset_px = gap_px + DESCENDER_COMPENSATE_PX * scale;
        paints.push(label(
            offset_below(center, start, end, context.resolution, offset_px),
            label_text(line, FONT),
            Baseline::Top,
        ));
    }
    paints
}

pub fn linear_target_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    linear_target_paints(
        feature,
        context,
        full_label(name, feature.designation()),
        None,
    )
}

pub fn linear_smoke_target_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    linear_target_paints(
        feature,
        context,
        full_label(name, feature.designation()),
        Some("SMOKE"),
    )
}

pub fn final_protective_fire_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    linear_target_paints(
        feature,
        context,
        feature.designation().to_owned(),
        Some("FPF"),
    )
}
