use crate::milgraphics::reference::symbology::decorations::text_width;
use crate::milgraphics::reference::symbology::label_fit::held_text_scale;
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{BASE_FONT_SIZE_PX, FONT, line_stroke};
use crate::milgraphics::reference::types::{Context, Feature, Paint};

pub fn security_operation_paint(label: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let mut paints = vec![Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature)),
    )];
    let inner_end = |arm: usize| feature.geometry.as_lines()?.get(arm)?.first().copied();
    let (Some(left), Some(right)) = (inner_end(0), inner_end(2)) else {
        return paints;
    };
    let symbol_px = feature.bounds.map_or(f64::INFINITY, |bounds| {
        bounds.width().max(bounds.height()) / context.resolution
    });
    let scale = held_text_scale(
        scale_of(feature, context),
        text_width(label, FONT, 1.0),
        BASE_FONT_SIZE_PX,
        symbol_px,
    );
    if scale != 0.0 {
        paints.extend(
            [left, right].map(|at| centered_label(at, label.to_owned(), FONT, scale, None)),
        );
    }
    paints
}
