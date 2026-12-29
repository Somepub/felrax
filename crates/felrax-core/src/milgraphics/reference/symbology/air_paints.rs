use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::area_label_paints::shorter_side_px;
use crate::milgraphics::reference::symbology::label_fit::{fit_label_scale, widest_line};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, full_label, label_text, legible_designation, scale_of,
};
use crate::milgraphics::reference::symbology::style::{
    BASE_FONT_SIZE_PX, FONT, MIN_LEGIBLE_TEXT_PX,
};
use crate::milgraphics::reference::symbology::symbol_fit::FIT_SHARE;
use crate::milgraphics::reference::types::{Align, Baseline, Context, Feature, Paint, Text};

fn label_block(names: &[&str], prefix: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let (Some(&first), Some(at)) = (names.first(), feature.geometry.as_point()) else {
        return Vec::new();
    };
    let widest = widest_line(names, FONT, 1.0);
    let desired = scale_of(feature, context);
    let shorter = shorter_side_px(feature, context);
    let across = if widest > 0.0 {
        (shorter * FIT_SHARE) / widest
    } else {
        f64::INFINITY
    };
    let scale = desired.min(across).min(fit_label_scale(
        feature, context, at, names, FONT, desired, 0.0,
    ));
    if !prefix.is_empty() && BASE_FONT_SIZE_PX * scale < MIN_LEGIBLE_TEXT_PX {
        let (text, scale) = legible_designation(first.to_owned(), prefix, scale, FONT, shorter);
        return if text.is_empty() {
            Vec::new()
        } else {
            vec![centered_label(at, text, FONT, scale, None)]
        };
    }
    vec![Paint::text(
        at,
        Text {
            align: Some(Align::Left),
            justify: Some(Align::Left),
            baseline: Some(Baseline::Middle),
            offset_x_px: Some(-(widest * scale) / 2.0),
            scale: Some(scale),
            ..label_text(names.join("\n"), FONT)
        },
    )]
}

pub fn air_coordinating_area_label_paint(
    name: Name,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let identifier = name.label().trim();
    let mut names = vec![identifier, feature.designation().trim()];
    names.retain(|line| !line.is_empty());
    label_block(&names, identifier, feature, context)
}

pub fn airspace_coordination_area_label_paint(
    name: Name,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let identifier = full_label(name, feature.designation());
    let mut names = vec![identifier.trim()];
    names.retain(|line| !line.is_empty());
    label_block(&names, name.label().trim(), feature, context)
}
