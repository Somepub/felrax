use crate::milgraphics::reference::symbology::decorations::{
    end_mark_scale, path_length, split_path_around, text_width,
};
use crate::milgraphics::reference::symbology::escort_and_demonstration_paints::barbs;
use crate::milgraphics::reference::symbology::label_fit::{
    letter_gap_clearance, letter_in_gap_scale,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{
    BASE_FONT_SIZE_PX, CONFIGURED_LABEL_SCALE, FONT, line_stroke,
};
use crate::milgraphics::reference::types::{Context, Feature, Geom, Paint};

const ARROWHEAD_PX: f64 = 26.0;
const ARROWHEAD_HALF_ANGLE_DEG: f64 = 22.0;
const LETTER_PADDING_PX: f64 = 5.0;

pub fn swept_arc_task_paint(letter: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(parts) = feature.geometry.as_lines() else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let Some(arc) = parts.get(1).filter(|arc| arc.len() >= 3) else {
        return vec![Paint::stroke(feature.geometry.clone(), stroke)];
    };
    let resolution = context.resolution;
    let scale = if letter.is_empty() {
        0.0
    } else {
        letter_in_gap_scale(
            scale_of(feature, context),
            text_width(letter, FONT, 1.0),
            BASE_FONT_SIZE_PX,
            path_length(arc) / resolution,
        )
    };
    let middle = arc.len() / 2;
    let runs = if scale > 0.0 {
        let half_gap_px = text_width(letter, FONT, scale) / 2.0
            + letter_gap_clearance(LETTER_PADDING_PX, scale, CONFIGURED_LABEL_SCALE);
        split_path_around(arc, path_length(&arc[..=middle]), half_gap_px * resolution)
    } else {
        Vec::new()
    };
    let drawn = if runs.is_empty() {
        parts.clone()
    } else {
        [vec![parts[0].clone()], runs].concat()
    };
    let mut paints = vec![Paint::stroke(Geom::MultiLineString(drawn), stroke.clone())];
    let head_scale = end_mark_scale(arc, context.arrowhead_resolution, ARROWHEAD_PX);
    if head_scale > 0.0
        && let Some(barbs) = barbs(
            arc[arc.len() - 2],
            arc[arc.len() - 1],
            ARROWHEAD_PX * head_scale * context.arrowhead_resolution,
            ARROWHEAD_HALF_ANGLE_DEG,
        )
    {
        paints.push(Paint::stroke(Geom::MultiLineString(barbs), stroke));
    }
    if scale > 0.0 {
        paints.push(centered_label(
            arc[middle],
            letter.to_owned(),
            FONT,
            scale,
            None,
        ));
    }
    paints
}
