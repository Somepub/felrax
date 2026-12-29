use crate::milgraphics::reference::symbology::mobility_paints::passage_lane_paint;
use crate::milgraphics::reference::symbology::style::line_stroke;
use crate::milgraphics::reference::types::{Color, Context, Feature, Geom, Line, P, Paint};

const PYLON: [&[P]; 7] = [
    &[[19.0, 85.0], [19.0, 67.0], [177.0, 67.0], [177.0, 86.0]],
    &[[98.0, 15.0], [92.0, 112.0], [56.0, 445.0]],
    &[[105.0, 83.0], [145.0, 446.0]],
    &[[98.0, 338.0], [56.0, 445.0]],
    &[[98.0, 338.0], [145.0, 446.0]],
    &[[82.0, 208.0], [125.0, 208.0]],
    &[[111.0, 86.0], [228.0, 336.0]],
];
const PYLON_FOOT_X: f64 = 100.0;
const PYLON_GROUND_Y: f64 = 446.0;
const PYLON_TOP_Y: f64 = 15.0;
const PYLON_ANCHOR_Y: f64 = (PYLON_TOP_Y + PYLON_GROUND_Y) / 2.0;
const PYLON_HEIGHT_PX: f64 = 26.0;
const PYLON_COLOR: Color = Color::rgb(0x80, 0, 0x80);

fn pylon_at(anchor: P, context: &Context) -> impl Iterator<Item = Line> {
    let k = (PYLON_HEIGHT_PX * context.resolution) / (PYLON_GROUND_Y - PYLON_TOP_Y);
    PYLON.into_iter().map(move |path| {
        path.iter()
            .map(|[x, y]| {
                [
                    anchor[0] + (x - PYLON_FOOT_X) * k,
                    anchor[1] + (PYLON_ANCHOR_Y - y) * k,
                ]
            })
            .collect()
    })
}

pub fn safe_lane_or_gap_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    passage_lane_paint(feature, context)
}

pub fn overhead_wire_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = feature.geometry.as_line().filter(|line| line.len() >= 2) else {
        return Vec::new();
    };
    let pylons = coords
        .iter()
        .flat_map(|&at| pylon_at(at, context))
        .collect();
    vec![
        Paint::stroke(feature.geometry.clone(), line_stroke(Color::BLACK)),
        Paint::stroke(Geom::MultiLineString(pylons), line_stroke(PYLON_COLOR)),
    ]
}
