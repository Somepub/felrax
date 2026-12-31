use crate::milgraphics::reference::symbology::decorations::text_width;
use crate::milgraphics::reference::symbology::style::{BASE_FONT_SIZE_PX, MIN_LEGIBLE_TEXT_PX};
use crate::milgraphics::reference::symbology::symbol_fit::point_in_ring;
use crate::milgraphics::reference::types::{Context, Feature, Font, Geom, P};

pub const LINE_HEIGHT: f64 = 1.32;
const LABEL_FIT_SHARE: f64 = 0.9;
const SEARCH_STEPS: usize = 20;
const BOX_SAMPLES: [P; 8] = [
    [-1.0, -1.0],
    [0.0, -1.0],
    [1.0, -1.0],
    [-1.0, 0.0],
    [1.0, 0.0],
    [-1.0, 1.0],
    [0.0, 1.0],
    [1.0, 1.0],
];
pub const LABEL_GRAPHIC_SHARE: f64 = 0.25;
const CAP_MAX_ASPECT: f64 = 2.0;

pub fn positive(value: f64) -> bool {
    value > 0.0
}

pub fn cap_label_to_graphic(
    desired: f64,
    feature: &Feature,
    context: &Context,
    font_px: f64,
) -> f64 {
    cap_label_to_graphic_share(desired, feature, context, font_px, LABEL_GRAPHIC_SHARE)
}

pub fn cap_label_to_graphic_share(
    desired: f64,
    feature: &Feature,
    context: &Context,
    font_px: f64,
    share: f64,
) -> f64 {
    let Some(bounds) = feature.bounds else {
        return desired;
    };
    if !positive(desired) {
        return desired;
    }
    let width_px = bounds.width() / context.resolution;
    let height_px = bounds.height() / context.resolution;
    let longer = width_px.max(height_px);
    if !positive(longer) {
        return desired;
    }
    let size_px = width_px.min(height_px).max(longer / CAP_MAX_ASPECT);
    desired.min((share * size_px) / font_px)
}

pub fn label_gap_px(gap_px: f64, scale: f64) -> f64 {
    gap_px * scale
}

pub const LABEL_SPAN_SHARE: f64 = 0.7;

pub fn widest_line(lines: &[impl AsRef<str>], font: Font, scale: f64) -> f64 {
    lines
        .iter()
        .map(|line| text_width(line.as_ref(), font, scale))
        .fold(f64::NEG_INFINITY, f64::max)
}

pub fn cap_label_to_span(value: &str, font: Font, desired: f64, span_px: f64) -> f64 {
    cap_label_to_span_share(value, font, desired, span_px, LABEL_SPAN_SHARE)
}

pub fn cap_label_to_span_share(
    value: &str,
    font: Font,
    desired: f64,
    span_px: f64,
    share: f64,
) -> f64 {
    if !positive(span_px) || !positive(desired) {
        return desired;
    }
    let natural = widest_line(&value.split('\n').collect::<Vec<_>>(), font, 1.0);
    if !positive(natural) {
        return desired;
    }
    desired.min((span_px * share) / natural)
}

fn largest_that_fits(high: f64, fits: &dyn Fn(f64) -> bool) -> f64 {
    let (mut low, mut high) = (0.0, high);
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

pub fn fit_label_scale(
    feature: &Feature,
    context: &Context,
    at: P,
    lines: &[impl AsRef<str>],
    font: Font,
    desired: f64,
    offset_y_px: f64,
) -> f64 {
    let Some(ring) = feature.ring.as_ref().filter(|ring| ring.len() >= 3) else {
        return desired;
    };
    let drawn: Vec<&str> = lines
        .iter()
        .map(AsRef::as_ref)
        .filter(|line| !line.trim().is_empty())
        .collect();
    if drawn.is_empty() || !positive(desired) {
        return desired;
    }
    let half_width_px = widest_line(&drawn, font, 1.0) / 2.0;
    let half_height_px = (drawn.len() as f64 * BASE_FONT_SIZE_PX * LINE_HEIGHT) / 2.0;
    if !positive(half_width_px) || !positive(half_height_px) {
        return desired;
    }
    let fits = |scale: f64| {
        let half_w = half_width_px * scale * context.resolution * (1.0 / LABEL_FIT_SHARE);
        let half_h = half_height_px * scale * context.resolution * (1.0 / LABEL_FIT_SHARE);
        let cy = at[1] - offset_y_px * scale * context.resolution;
        BOX_SAMPLES
            .iter()
            .all(|[u, v]| point_in_ring(ring, [at[0] + u * half_w, cy + v * half_h]))
    };
    if fits(desired) {
        return desired;
    }
    largest_that_fits(desired, &fits)
}

pub fn lifted_anchor(feature: &Feature, meters: f64, pad: f64) -> Feature {
    let Some([x, y]) = feature.geometry.as_point() else {
        return feature.clone();
    };
    if meters == 0.0 || meters.is_nan() {
        return feature.clone();
    }
    let mut lift = meters;
    if let Some(ring) = feature.ring.as_ref().filter(|ring| ring.len() >= 3) {
        let inside = |l: f64| point_in_ring(ring, [x, y + l + pad]);
        if !inside(lift) {
            lift = largest_that_fits(lift, &inside);
        }
    }
    if lift == 0.0 {
        return feature.clone();
    }
    feature.with_geometry(Geom::Point([x, y + lift]))
}

pub const LETTER_GRAPHIC_RATIO: f64 = 2.0;

pub fn letter_in_gap_scale(desired: f64, letter_px: f64, font_px: f64, graphic_px: f64) -> f64 {
    if !positive(desired) || !positive(font_px) || desired * font_px < MIN_LEGIBLE_TEXT_PX {
        return 0.0;
    }
    if fits_graphic(desired, letter_px, font_px, graphic_px) {
        desired
    } else {
        0.0
    }
}

pub fn held_text_scale(desired: f64, letter_px: f64, font_px: f64, graphic_px: f64) -> f64 {
    if !positive(desired) || !positive(font_px) {
        return 0.0;
    }
    let scale = desired.max(MIN_LEGIBLE_TEXT_PX / font_px);
    if fits_graphic(scale, letter_px, font_px, graphic_px) {
        scale
    } else {
        0.0
    }
}

pub fn fits_graphic(scale: f64, letter_px: f64, font_px: f64, graphic_px: f64) -> bool {
    positive(graphic_px) && graphic_px >= LETTER_GRAPHIC_RATIO * letter_px.max(font_px) * scale
}

pub fn letter_gap_clearance(clearance_px: f64, scale: f64, design_scale: f64) -> f64 {
    if design_scale > 0.0 {
        clearance_px * (scale / design_scale).min(1.0)
    } else {
        clearance_px
    }
}
