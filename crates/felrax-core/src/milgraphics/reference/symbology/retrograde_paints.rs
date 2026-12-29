use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::{
    segment_length, text_width, upright_rotation,
};
use crate::milgraphics::reference::symbology::label_fit::{
    letter_gap_clearance, letter_in_gap_scale,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of_font,
};
use crate::milgraphics::reference::symbology::style::{
    CONFIGURED_LABEL_SCALE, RATIO_LOCKED_LABEL_FONT, RATIO_LOCKED_LABEL_FONT_PX, line_stroke,
};
use crate::milgraphics::reference::types::{Context, Feature, Geom, Paint};

const GAP_PADDING_PX: f64 = 4.0;
const GAP_POSITION: f64 = 0.5;

fn letter_scale(feature: &Feature, context: &Context, label: &str, segment_px: f64) -> f64 {
    if label.is_empty() {
        return 0.0;
    }
    letter_in_gap_scale(
        scale_of_font(feature, context, RATIO_LOCKED_LABEL_FONT_PX),
        text_width(label, RATIO_LOCKED_LABEL_FONT, 1.0),
        RATIO_LOCKED_LABEL_FONT_PX,
        feature.bounds.map_or(segment_px, |bounds| {
            bounds.width().max(bounds.height()) / context.resolution
        }),
    )
}

pub fn retrograde_task_paint(
    label: &str,
    _name: Name,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let Some([base, rest @ ..]) = feature.geometry.as_lines().map(Vec::as_slice) else {
        return Vec::new();
    };
    let &[p1, p2, ..] = base.as_slice() else {
        return Vec::new();
    };
    let length = segment_length(p1, p2);
    if length == 0.0 {
        return Vec::new();
    }
    let scale = letter_scale(feature, context, label, length / context.resolution);
    let half_gap_px = if scale > 0.0 {
        text_width(label, RATIO_LOCKED_LABEL_FONT, scale) / 2.0
            + letter_gap_clearance(GAP_PADDING_PX, scale, CONFIGURED_LABEL_SCALE)
    } else {
        0.0
    };
    let ratio = (half_gap_px * context.resolution) / length;
    let (dx, dy) = (p2[0] - p1[0], p2[1] - p1[1]);
    let at = |t: f64| [p1[0] + dx * t, p1[1] + dy * t];
    let (gap_a, gap_b) = (at(GAP_POSITION - ratio), at(GAP_POSITION + ratio));
    let mut outline = rest.to_vec();
    outline.extend([vec![p1, gap_a], vec![gap_b, p2]]);
    let mut paints = Vec::new();
    if scale > 0.0 {
        paints.push(centered_label(
            [(gap_a[0] + gap_b[0]) / 2.0, (gap_a[1] + gap_b[1]) / 2.0],
            label.to_owned(),
            RATIO_LOCKED_LABEL_FONT,
            scale,
            Some(upright_rotation(p1, p2)),
        ));
    }
    paints.push(Paint::stroke(
        Geom::MultiLineString(outline),
        line_stroke(line_color_of(feature)),
    ));
    paints
}
