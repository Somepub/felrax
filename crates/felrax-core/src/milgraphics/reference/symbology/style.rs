use crate::milgraphics::reference::types::{Color, Font, Stroke};

pub const ENEMY: &str = "ENY";
pub const BASE_FONT_SIZE_PX: f64 = 16.0;
pub const LINE_WIDTH: f64 = 2.0;
pub const HALO_WIDTH: f64 = 4.0;
pub const MIN_LEGIBLE_TEXT_PX: f64 = 6.0;
pub const FONT: Font = Font::bold(BASE_FONT_SIZE_PX);
pub const RATIO_LOCKED_LABEL_FONT_PX: f64 = 24.0;
pub const RATIO_LOCKED_LABEL_FONT: Font = Font::bold(RATIO_LOCKED_LABEL_FONT_PX);
pub const MAX_GRAPHIC_LABEL_SCALE: f64 = 1.5;
pub const CONFIGURED_LABEL_SCALE: f64 = 1.0;
const MIN_LABEL_ZOOM_MULTIPLIER: f64 = 0.3;
const TEXT_RESOLUTION_FALLBACK: f64 = 3000.0;
const GRAPHIC_LABEL_FRACTION: f64 = 0.5;
pub const RATIO_LOCKED_LABEL_FRACTION: f64 = 0.3;
pub const CAP_HEIGHT_FRACTION: f64 = 0.72;
pub const CONTAIN_TIC_COUNT: usize = 11;

pub fn line_stroke(color: Color) -> Stroke {
    Stroke::new(color, LINE_WIDTH)
}

pub fn label_scale(drawing_resolution: Option<f64>, resolution: f64) -> f64 {
    let zoom = match drawing_resolution {
        Some(value) if value > 0.0 => value / resolution,
        _ => (TEXT_RESOLUTION_FALLBACK / resolution).sqrt(),
    };
    zoom.clamp(MIN_LABEL_ZOOM_MULTIPLIER, MAX_GRAPHIC_LABEL_SCALE)
}

fn sized_label_scale(
    graphic_size: Option<f64>,
    drawing_resolution: Option<f64>,
    resolution: f64,
    fraction: f64,
) -> f64 {
    match graphic_size {
        Some(size) if size > 0.0 => {
            MAX_GRAPHIC_LABEL_SCALE.min(fraction * (size / resolution) / BASE_FONT_SIZE_PX)
        }
        _ => label_scale(drawing_resolution, resolution),
    }
}

pub fn graphic_label_scale(
    graphic_size: Option<f64>,
    drawing_resolution: Option<f64>,
    resolution: f64,
) -> f64 {
    sized_label_scale(
        graphic_size,
        drawing_resolution,
        resolution,
        GRAPHIC_LABEL_FRACTION,
    )
}

pub fn ratio_locked_label_scale(
    graphic_size: Option<f64>,
    drawing_resolution: Option<f64>,
    resolution: f64,
) -> f64 {
    sized_label_scale(
        graphic_size,
        drawing_resolution,
        resolution,
        RATIO_LOCKED_LABEL_FRACTION,
    )
}

pub fn arc_tic_fraction() -> f64 {
    RATIO_LOCKED_LABEL_FRACTION
        * (RATIO_LOCKED_LABEL_FONT_PX / BASE_FONT_SIZE_PX)
        * CAP_HEIGHT_FRACTION
}

pub fn arc_tic_count(span_degrees: f64) -> usize {
    let step = (2.0 * (arc_tic_fraction() / 2.0).min(1.0).asin() * 180.0) / std::f64::consts::PI;
    ((span_degrees.abs() / step + 0.5).floor() + 1.0).max(2.0) as usize
}

const FALLBACK_EM: f64 = 0.6;

const BOLD_EM: [f64; 95] = [
    0.278, 0.333, 0.474, 0.556, 0.556, 0.889, 0.722, 0.238, 0.333, 0.333, 0.389, 0.584, 0.278,
    0.333, 0.278, 0.278, 0.556, 0.556, 0.556, 0.556, 0.556, 0.556, 0.556, 0.556, 0.556, 0.556,
    0.333, 0.333, 0.584, 0.584, 0.584, 0.611, 0.975, 0.722, 0.722, 0.722, 0.722, 0.667, 0.611,
    0.778, 0.722, 0.278, 0.556, 0.722, 0.611, 0.833, 0.722, 0.778, 0.667, 0.778, 0.722, 0.667,
    0.611, 0.722, 0.667, 0.944, 0.667, 0.667, 0.611, 0.333, 0.278, 0.333, 0.584, 0.556, 0.333,
    0.556, 0.611, 0.556, 0.611, 0.556, 0.333, 0.611, 0.611, 0.278, 0.278, 0.556, 0.278, 0.889,
    0.611, 0.611, 0.611, 0.611, 0.389, 0.556, 0.333, 0.611, 0.556, 0.778, 0.556, 0.556, 0.5, 0.389,
    0.28, 0.389, 0.584,
];

const REGULAR_EM: [f64; 95] = [
    0.278, 0.278, 0.355, 0.556, 0.556, 0.889, 0.667, 0.191, 0.333, 0.333, 0.389, 0.584, 0.278,
    0.333, 0.278, 0.278, 0.556, 0.556, 0.556, 0.556, 0.556, 0.556, 0.556, 0.556, 0.556, 0.556,
    0.278, 0.278, 0.584, 0.584, 0.584, 0.556, 1.015, 0.667, 0.667, 0.722, 0.722, 0.667, 0.611,
    0.778, 0.722, 0.278, 0.5, 0.667, 0.556, 0.833, 0.722, 0.778, 0.667, 0.778, 0.722, 0.667, 0.611,
    0.722, 0.667, 0.944, 0.667, 0.667, 0.611, 0.278, 0.278, 0.278, 0.469, 0.556, 0.333, 0.556,
    0.556, 0.5, 0.556, 0.556, 0.278, 0.556, 0.556, 0.222, 0.222, 0.5, 0.222, 0.833, 0.556, 0.556,
    0.556, 0.556, 0.333, 0.5, 0.278, 0.556, 0.5, 0.722, 0.5, 0.5, 0.5, 0.334, 0.26, 0.334, 0.584,
];

pub fn measure_text(text: &str, font: Font) -> f64 {
    let widths = if font.bold { &BOLD_EM } else { &REGULAR_EM };
    let em: f64 = text
        .chars()
        .map(|glyph| {
            (glyph as usize)
                .checked_sub(32)
                .and_then(|code| widths.get(code))
                .copied()
                .unwrap_or(FALLBACK_EM)
        })
        .sum();
    em * font.px
}
