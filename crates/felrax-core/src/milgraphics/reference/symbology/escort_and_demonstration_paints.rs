use crate::milgraphics::reference::symbology::decorations::{
    center_segment_index, end_frame, end_mark_scale, lerp, path_length, segment_length,
    solid_arrow_head, split_path_around, text_width, upright_rotation,
};
use crate::milgraphics::reference::symbology::label_fit::{
    LETTER_GRAPHIC_RATIO, letter_gap_clearance, letter_in_gap_scale,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, format_full_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{
    BASE_FONT_SIZE_PX, CONFIGURED_LABEL_SCALE, FONT, line_stroke,
};
use crate::milgraphics::reference::types::{Align, Context, Feature, Geom, Line, P, Paint, Text};

const ESCORT_LEG_PX: f64 = 34.0;
const ESCORT_GAP_PADDING_PX: f64 = 6.0;
const ESCORT_MAX_GAP: f64 = 0.45;
const ESCORT_SYMBOL_SHARE: f64 = 0.16;
const MIN_SYMBOL_SIZE_PX: f64 = 8.0;
const MAX_SYMBOL_SIZE_PX: f64 = 96.0;
const DEMONSTRATION_ARROW_PX: f64 = 30.0;
const DEMONSTRATION_ARROW_HALF_ANGLE_DEG: f64 = 30.0;
const DEMONSTRATION_LABEL_PADDING_PX: f64 = 6.0;
const DEMONSTRATION_LABEL_LEG_SHARE: f64 = 0.55;

pub fn barbs(from: P, tip: P, size: f64, half_angle_deg: f64) -> Option<Vec<Line>> {
    match solid_arrow_head(from, tip, size, half_angle_deg)?.as_slice() {
        &[tip, left, right, ..] => Some(vec![vec![tip, left], vec![tip, right]]),
        _ => None,
    }
}

pub fn escort_paint(letter: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = feature.geometry.as_line().filter(|path| path.len() >= 2) else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let (start, end) = (path[0], path[path.len() - 1]);
    let span = segment_length(start, end);
    if span == 0.0 {
        return vec![Paint::stroke(feature.geometry.clone(), stroke)];
    }
    let resolution = context.resolution;
    let span_px = span / resolution;
    let scale = if letter.is_empty() {
        0.0
    } else {
        letter_in_gap_scale(
            scale_of(feature, context),
            text_width(letter, FONT, 1.0),
            BASE_FONT_SIZE_PX,
            span_px,
        )
    };
    let symbol_px = (span_px * ESCORT_SYMBOL_SHARE).clamp(MIN_SYMBOL_SIZE_PX, MAX_SYMBOL_SIZE_PX);
    let (letter_px, padding_px) = if scale > 0.0 {
        (
            text_width(letter, FONT, scale),
            letter_gap_clearance(ESCORT_GAP_PADDING_PX, scale, CONFIGURED_LABEL_SCALE),
        )
    } else {
        (0.0, ESCORT_GAP_PADDING_PX)
    };
    let half_gap_px = letter_px + symbol_px / 2.0 + padding_px;
    let gap = ((half_gap_px * resolution) / span).min(ESCORT_MAX_GAP);
    let before = lerp(start, end, 0.5 - gap);
    let after = lerp(start, end, 0.5 + gap);
    let mut bar = vec![vec![start, before], vec![after, end]];
    let leg_scale = end_mark_scale(path, resolution, ESCORT_LEG_PX);
    if leg_scale > 0.0 {
        let depth = ESCORT_LEG_PX * leg_scale * resolution;
        for (at_start, sign) in [(true, -1.0), (false, 1.0)] {
            if let Some(frame) = end_frame(path, at_start) {
                bar.push(vec![
                    frame.origin,
                    [
                        frame.origin[0] + frame.v[0] * depth * sign,
                        frame.origin[1] + frame.v[1] * depth * sign,
                    ],
                ]);
            }
        }
    }
    let mut paints = vec![Paint::stroke(Geom::MultiLineString(bar), stroke)];
    if scale > 0.0 {
        let rotation = Some(upright_rotation(start, end));
        for (at, align) in [(before, Align::Right), (after, Align::Left)] {
            let label = centered_label(at, letter.to_owned(), FONT, scale, rotation);
            paints.push(Paint {
                text: label.text.map(|text| Text {
                    align: Some(align),
                    ..text
                }),
                ..Paint::new(label.geometry)
            });
        }
    }
    paints
}

fn demonstration_text_scale(feature: &Feature, context: &Context, text: &str, leg_px: f64) -> f64 {
    let width = text_width(text, FONT, 1.0);
    let room = leg_px * DEMONSTRATION_LABEL_LEG_SHARE;
    let own = scale_of(feature, context);
    let desired = if width > 0.0 {
        own.min(room / width)
    } else {
        own
    };
    letter_in_gap_scale(
        desired,
        width,
        BASE_FONT_SIZE_PX,
        room * LETTER_GRAPHIC_RATIO * 1.001,
    )
}

pub fn demonstration_paint(label: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(parts) = feature.geometry.as_lines() else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let mut paints = vec![Paint::stroke(feature.geometry.clone(), stroke.clone())];
    let [leg, rest @ ..] = parts.as_slice() else {
        return paints;
    };
    if rest.len() < 2 || leg.len() < 2 {
        return paints;
    }
    let resolution = context.resolution;
    let head_scale = end_mark_scale(leg, context.arrowhead_resolution, DEMONSTRATION_ARROW_PX);
    if head_scale > 0.0
        && let Some(barbs) = barbs(
            leg[1],
            leg[0],
            DEMONSTRATION_ARROW_PX * head_scale * context.arrowhead_resolution,
            DEMONSTRATION_ARROW_HALF_ANGLE_DEG,
        )
    {
        paints.push(Paint::stroke(Geom::MultiLineString(barbs), stroke.clone()));
    }
    let text = format_full_label(label, feature.designation().trim());
    let length = path_length(leg);
    let scale = demonstration_text_scale(feature, context, &text, length / resolution);
    if scale == 0.0 {
        return paints;
    }
    let half_gap = (text_width(&text, FONT, scale) / 2.0
        + letter_gap_clearance(
            DEMONSTRATION_LABEL_PADDING_PX,
            scale,
            CONFIGURED_LABEL_SCALE,
        ))
        * resolution;
    let runs = split_path_around(leg, length / 2.0, half_gap);
    if !runs.is_empty() {
        paints[0] = Paint::stroke(
            Geom::MultiLineString([runs.as_slice(), rest].concat()),
            stroke,
        );
    }
    let index = center_segment_index(leg);
    let (a, b) = (leg[index], leg[index + 1]);
    paints.push(centered_label(
        [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
        text,
        FONT,
        scale,
        Some(upright_rotation(a, b)),
    ));
    paints
}
