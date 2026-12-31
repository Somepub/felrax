use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::label_fit::{label_gap_px, lifted_anchor};
use crate::milgraphics::reference::symbology::paint_functions::{
    full_label, label_text, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{FONT, line_stroke};
use crate::milgraphics::reference::symbology::symbol_fit::{fit_symbol_scale, sample_segments};
use crate::milgraphics::reference::types::{
    Align, Baseline, Context, Feature, Geom, P, Paint, Painter, Text,
};

const HALF_WIDTH: f64 = 200_000.0;
const HALF_HEIGHT: f64 = 120_000.0;
const ARMS: [[P; 2]; 2] = [
    [[-HALF_WIDTH, 0.0], [HALF_WIDTH, 0.0]],
    [[-HALF_WIDTH, -HALF_HEIGHT], [HALF_WIDTH, HALF_HEIGHT]],
];
const LABEL_CLEARANCE_PX: f64 = 10.0;
const LABEL_BLOCK_PX: f64 = 20.0;
const AIRFIELD_LABEL_GAP_PX: f64 = 8.0;

pub fn airfield_point_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    if feature
        .geometry
        .as_lines()
        .is_none_or(|lines| lines.len() < 2)
    {
        return Vec::new();
    }
    vec![Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature)),
    )]
}

pub fn airfield_point_label_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let text = full_label(name, feature.designation());
    let text = text.trim();
    let (Some(center), Some(bounds), false) =
        (feature.geometry.as_point(), feature.bounds, text.is_empty())
    else {
        return Vec::new();
    };
    let scale = scale_of(feature, context);
    let gap = label_gap_px(AIRFIELD_LABEL_GAP_PX, scale) * context.resolution;
    vec![Paint::text(
        [bounds.max_x + gap, center[1]],
        Text {
            align: Some(Align::Left),
            baseline: Some(Baseline::Middle),
            scale: Some(scale),
            ..label_text(text.to_owned(), FONT)
        },
    )]
}

pub fn airfield_paint(label: Painter, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(center) = feature.geometry.as_point() else {
        return label(feature, context);
    };
    let samples = sample_segments(&ARMS);
    let scale = fit_symbol_scale(feature, center, HALF_WIDTH, HALF_HEIGHT, &samples);
    let lift = HALF_HEIGHT * scale + (LABEL_CLEARANCE_PX + LABEL_BLOCK_PX) * context.resolution;
    let pad = LABEL_CLEARANCE_PX * context.resolution;
    let place = |[x, y]: P| [center[0] + x * scale, center[1] + y * scale];
    let mut paints = label(&lifted_anchor(feature, lift, pad), context);
    paints.push(Paint::stroke(
        Geom::MultiLineString(ARMS.map(|arm| arm.map(place).to_vec()).to_vec()),
        line_stroke(line_color_of(feature)),
    ));
    paints
}
