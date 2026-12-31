use crate::milgraphics::reference::core::js::hypot;
use crate::milgraphics::reference::symbology::decorations::{
    projected_mid_segment, segment_length, text_width, upright_rotation,
};
use crate::milgraphics::reference::symbology::label_fit::{
    letter_gap_clearance, letter_in_gap_scale,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, symbol_letter_scale,
};
use crate::milgraphics::reference::symbology::style::{
    CONFIGURED_LABEL_SCALE, RATIO_LOCKED_LABEL_FONT, RATIO_LOCKED_LABEL_FONT_PX, line_stroke,
};
use crate::milgraphics::reference::types::{Context, Feature, Fill, Geom, Line, P, Paint};
use std::f64::consts::PI;

const OPTICAL_CENTER_PX_PER_SCALE: f64 = 2.2;
const FLAT_GAP_PX: f64 = 10.0;
const GLYPH_GAP_PADDING_PX: f64 = 4.0;
const FILLED_HEAD_HALF_ANGLE_DEG: f64 = 24.0;
const MIDDLE_LINE: usize = 4;

fn block_letter_scale(feature: &Feature, context: &Context, label: &str, p1: P, p2: P) -> f64 {
    if label.is_empty() {
        return 0.0;
    }
    letter_in_gap_scale(
        symbol_letter_scale(feature, context, RATIO_LOCKED_LABEL_FONT_PX),
        text_width(label, RATIO_LOCKED_LABEL_FONT, 1.0),
        RATIO_LOCKED_LABEL_FONT_PX,
        segment_length(p1, p2) / context.resolution,
    )
}

struct Cut {
    before: Line,
    after: Line,
    middle: P,
}

fn cut_gap(p1: P, p2: P, t: f64, half_gap: f64) -> Cut {
    let (dx, dy) = (p2[0] - p1[0], p2[1] - p1[1]);
    let length = hypot(dx, dy);
    let ratio = if length == 0.0 {
        0.0
    } else {
        half_gap / length
    };
    let at = |t: f64| [p1[0] + dx * t, p1[1] + dy * t];
    let (gap_a, gap_b) = (at(t - ratio), at(t + ratio));
    Cut {
        before: vec![p1, gap_a],
        after: vec![gap_b, p2],
        middle: [(gap_a[0] + gap_b[0]) / 2.0, (gap_a[1] + gap_b[1]) / 2.0],
    }
}

fn gap_label(at: P, text: &str, scale: f64, rotation: f64, optical_center: bool) -> Paint {
    let mut paint = centered_label(
        at,
        text.to_owned(),
        RATIO_LOCKED_LABEL_FONT,
        scale,
        Some(rotation),
    );
    if let Some(text) = paint.text.as_mut().filter(|_| optical_center) {
        text.offset_y_px = Some(OPTICAL_CENTER_PX_PER_SCALE * scale);
    }
    paint
}

fn outline_paint(outline: Vec<Line>, feature: &Feature) -> Paint {
    Paint::stroke(
        Geom::MultiLineString(outline),
        line_stroke(line_color_of(feature)),
    )
}

fn flat_half_gap(scale: f64, context: &Context) -> f64 {
    letter_gap_clearance(FLAT_GAP_PX, scale, CONFIGURED_LABEL_SCALE) * context.resolution
}

pub fn breach_paint(label: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let mut outline = feature.geometry.line_work();
    let Some(&[start, end, ..]) = outline.pop().as_deref() else {
        return Vec::new();
    };
    let mut paints = Vec::new();
    let scale = block_letter_scale(feature, context, label, start, end);
    if scale == 0.0 {
        outline.push(vec![start, end]);
    } else {
        let cut = cut_gap(start, end, 0.5, flat_half_gap(scale, context));
        outline.extend([cut.before, cut.after]);
        paints.push(gap_label(cut.middle, label, scale, 0.0, false));
    }
    paints.push(outline_paint(outline, feature));
    paints
}

fn slim_filled_head(head: &[P]) -> Option<Line> {
    let &[left, tip, right] = head else {
        return None;
    };
    let base = [(left[0] + right[0]) / 2.0, (left[1] + right[1]) / 2.0];
    let length = segment_length(base, tip);
    let half_width = segment_length(base, left);
    if length == 0.0 || half_width == 0.0 {
        return None;
    }
    let k = (length * ((FILLED_HEAD_HALF_ANGLE_DEG * PI) / 180.0).tan()) / half_width;
    let pull = |p: P| {
        [
            base[0] + (p[0] - base[0]) * k,
            base[1] + (p[1] - base[1]) * k,
        ]
    };
    Some(vec![tip, pull(left), pull(right), tip])
}

pub fn clear_paint(
    label: &str,
    t: f64,
    filled_heads: &[usize],
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let lines = feature.geometry.line_work();
    let Some(&[start, end, ..]) = lines.get(MIDDLE_LINE).map(Vec::as_slice) else {
        return Vec::new();
    };
    let color = line_color_of(feature);
    let mut paints: Vec<Paint> = filled_heads
        .iter()
        .filter_map(|&i| slim_filled_head(lines.get(i)?))
        .map(|head| {
            Paint::fill_stroke(
                Geom::Polygon(vec![head]),
                Fill::new(color),
                line_stroke(color),
            )
        })
        .collect();
    let mut outline: Vec<Line> = lines
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i != MIDDLE_LINE && !filled_heads.contains(i))
        .map(|(_, line)| line)
        .collect();
    let scale = block_letter_scale(feature, context, label, start, end);
    if scale == 0.0 {
        outline.push(vec![start, end]);
    } else {
        let cut = cut_gap(start, end, t, flat_half_gap(scale, context));
        outline.extend([cut.before, cut.after]);
        paints.push(gap_label(
            cut.middle,
            label,
            scale,
            upright_rotation(start, end),
            true,
        ));
    }
    paints.push(outline_paint(outline, feature));
    paints
}

pub fn block_paint(label: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let mut outline = feature.geometry.line_work();
    if outline.first().is_none_or(|line| line.len() < 2) {
        return Vec::new();
    }
    let coords = outline.remove(0);
    if segment_length(coords[0], coords[coords.len() - 1]) == 0.0 {
        return if outline.is_empty() {
            Vec::new()
        } else {
            vec![outline_paint(outline, feature)]
        };
    }
    let (index, t) = projected_mid_segment(&coords);
    outline.extend(
        coords
            .windows(2)
            .enumerate()
            .filter(|&(i, _)| i != index)
            .map(|(_, pair)| pair.to_vec()),
    );
    let (p1, p2) = (coords[index], coords[index + 1]);
    let mut paints = Vec::new();
    let scale = block_letter_scale(feature, context, label, p1, p2);
    if scale == 0.0 {
        outline.push(vec![p1, p2]);
    } else {
        let half_gap = (text_width(label, RATIO_LOCKED_LABEL_FONT, scale) / 2.0
            + letter_gap_clearance(GLYPH_GAP_PADDING_PX, scale, CONFIGURED_LABEL_SCALE))
            * context.resolution;
        let cut = cut_gap(p1, p2, t, half_gap);
        outline.extend([cut.before, cut.after]);
        paints.push(gap_label(
            cut.middle,
            label,
            scale,
            upright_rotation(p1, p2),
            false,
        ));
    }
    paints.push(outline_paint(outline, feature));
    paints
}
