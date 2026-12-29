use crate::milgraphics::reference::symbology::decorations::text_width;
use crate::milgraphics::reference::symbology::paint_functions::{
    label_text, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{BASE_FONT_SIZE_PX, FONT, line_stroke};
use crate::milgraphics::reference::symbology::symbol_fit::{
    fit_symbol_scale, point_in_ring, sample_segments,
};
use crate::milgraphics::reference::types::{
    Align, Baseline, Context, Feature, Geom, P, Paint, Text,
};

const ARM: f64 = 200_000.0;
const ARMS: [[P; 2]; 2] = [[[-ARM, 0.0], [ARM, 0.0]], [[0.0, -ARM], [0.0, ARM]]];
const CROSS_MAX_HALF_PX: f64 = 35.0;
const LABEL_GAP_PX: f64 = 8.0;
const SEARCH_STEPS: usize = 24;

fn fit_label_in_quadrant(
    feature: &Feature,
    context: &Context,
    center: P,
    label: &str,
    desired: f64,
) -> f64 {
    let Some(ring) = feature
        .ring
        .as_ref()
        .filter(|ring| ring.len() >= 3 && desired > 0.0)
    else {
        return desired;
    };
    let fits = |scale: f64| {
        let gap = LABEL_GAP_PX * scale * context.resolution;
        let width = text_width(label, FONT, scale) * context.resolution;
        let height = BASE_FONT_SIZE_PX * scale * context.resolution;
        let (x, y) = (center[0] + gap, center[1] + gap);
        [
            [x, y],
            [x + width, y],
            [x + width, y + height],
            [x, y + height],
        ]
        .into_iter()
        .all(|corner| point_in_ring(ring, corner))
    };
    if fits(desired) {
        return desired;
    }
    let (mut low, mut high) = (0.0, desired);
    for _ in 0..SEARCH_STEPS {
        let mid = (low + high) / 2.0;
        if fits(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

pub fn aegis_single_target_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(center) = feature.geometry.as_point() else {
        return Vec::new();
    };
    let fitted = ARM * fit_symbol_scale(feature, center, ARM, ARM, &sample_segments(&ARMS));
    let scale = fitted.min(CROSS_MAX_HALF_PX * context.resolution) / ARM;
    let place = |[x, y]: P| [center[0] + x * scale, center[1] + y * scale];
    let stroke = line_stroke(line_color_of(feature));
    let mut paints: Vec<Paint> = ARMS
        .iter()
        .map(|arm| Paint::stroke(Geom::LineString(arm.map(place).to_vec()), stroke.clone()))
        .collect();
    let designation = feature.designation().trim();
    if !designation.is_empty() {
        let desired = scale_of(feature, context);
        let text_scale = fit_label_in_quadrant(feature, context, center, designation, desired);
        let gap = LABEL_GAP_PX * text_scale * context.resolution;
        paints.push(Paint::text(
            [center[0] + gap, center[1] + gap],
            Text {
                align: Some(Align::Left),
                baseline: Some(Baseline::Alphabetic),
                scale: Some(text_scale),
                ..label_text(designation.to_owned(), FONT)
            },
        ));
    }
    paints
}
