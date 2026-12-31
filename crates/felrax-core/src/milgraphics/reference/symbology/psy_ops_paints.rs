use crate::milgraphics::reference::symbology::paint_functions::{
    label_text, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{FONT, line_stroke};
use crate::milgraphics::reference::symbology::symbol_fit::{fit_symbol_scale, sample_segments};
use crate::milgraphics::reference::types::{
    Align, Baseline, Context, Feature, Fill, Geom, Line, P, Paint, Text,
};

const BODY_HALF_HEIGHT: f64 = 60_000.0;
const BODY_WIDTH: f64 = 0.91 * 2.0 * BODY_HALF_HEIGHT;
const HORN_WIDTH: f64 = 0.40 * 2.0 * BODY_HALF_HEIGHT;
const HORN_HALF_HEIGHT: f64 = 0.80 * 2.0 * BODY_HALF_HEIGHT;
const BAR_LENGTH: f64 = 0.36 * 2.0 * BODY_HALF_HEIGHT;
const BAR_HALF_THICKNESS: f64 = 0.075 * BODY_HALF_HEIGHT * 2.0 * 0.5;
const BAR_COUNT: usize = 4;
const BAR_STEP: f64 = (HORN_HALF_HEIGHT * 2.0) / BAR_COUNT as f64;
const GLYPH_HALF_WIDTH: f64 = (BODY_WIDTH + HORN_WIDTH + BAR_LENGTH) / 2.0;
const BODY_LEFT: f64 = -GLYPH_HALF_WIDTH;
const BODY_RIGHT: f64 = BODY_LEFT + BODY_WIDTH;
const HORN_RIGHT: f64 = BODY_RIGHT + HORN_WIDTH;
const BAR_RIGHT: f64 = HORN_RIGHT + BAR_LENGTH;
const SPEAKER: [P; 7] = [
    [BODY_LEFT, -BODY_HALF_HEIGHT],
    [BODY_RIGHT, -BODY_HALF_HEIGHT],
    [HORN_RIGHT, -HORN_HALF_HEIGHT],
    [HORN_RIGHT, HORN_HALF_HEIGHT],
    [BODY_RIGHT, BODY_HALF_HEIGHT],
    [BODY_LEFT, BODY_HALF_HEIGHT],
    [BODY_LEFT, -BODY_HALF_HEIGHT],
];
const INSET: f64 = 0.38;
const LABEL_GAP: f64 = 0.35;
const GLYPH_MAX_HALF_HEIGHT_PX: f64 = 26.0;

fn bars() -> [[P; 5]; BAR_COUNT] {
    std::array::from_fn(|i| {
        let y = -HORN_HALF_HEIGHT + BAR_STEP * (i as f64 + 0.5);
        let (low, high) = (y - BAR_HALF_THICKNESS, y + BAR_HALF_THICKNESS);
        [
            [HORN_RIGHT, low],
            [BAR_RIGHT, low],
            [BAR_RIGHT, high],
            [HORN_RIGHT, high],
            [HORN_RIGHT, low],
        ]
    })
}

fn samples() -> Line {
    let edges: Vec<[P; 2]> = SPEAKER.windows(2).map(|pair| [pair[0], pair[1]]).collect();
    let mut samples = sample_segments(&edges);
    samples.extend(bars().into_iter().flatten());
    samples
}

pub fn psy_ops_zone_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    if !matches!(
        feature.geometry,
        Geom::Polygon(_) | Geom::MultiLineString(_)
    ) {
        return Vec::new();
    }
    vec![Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature)),
    )]
}

pub fn psy_ops_mark_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(center) = feature.geometry.as_point() else {
        return Vec::new();
    };
    let fill = Fill::new(line_color_of(feature));
    let label_scale = scale_of(feature, context);
    let capped = (GLYPH_MAX_HALF_HEIGHT_PX * label_scale * context.resolution) / HORN_HALF_HEIGHT;
    let fitted = fit_symbol_scale(
        feature,
        center,
        GLYPH_HALF_WIDTH,
        HORN_HALF_HEIGHT,
        &samples(),
    );
    let scale = (fitted * INSET).min(capped);
    let at = |[x, y]: P| {
        [
            center[0] + (x - GLYPH_HALF_WIDTH) * scale,
            center[1] + y * scale,
        ]
    };
    let mut paints = vec![
        Paint::fill(Geom::Polygon(vec![SPEAKER.map(at).to_vec()]), fill),
        Paint::fill(
            Geom::MultiPolygon(
                bars()
                    .into_iter()
                    .map(|bar| vec![bar.map(at).to_vec()])
                    .collect(),
            ),
            fill,
        ),
    ];
    let designation = feature.designation().trim();
    if !designation.is_empty() {
        paints.push(Paint::text(
            [center[0] + GLYPH_HALF_WIDTH * scale * LABEL_GAP, center[1]],
            Text {
                align: Some(Align::Left),
                baseline: Some(Baseline::Middle),
                scale: Some(label_scale),
                ..label_text(designation.to_owned(), FONT)
            },
        ));
    }
    paints
}
