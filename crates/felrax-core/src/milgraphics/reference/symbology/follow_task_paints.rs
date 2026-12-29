use crate::milgraphics::reference::symbology::decorations::{
    segment_length, text_width, upright_rotation,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{FONT, line_stroke};
use crate::milgraphics::reference::types::{Context, Feature, Fill, Geom, P, Paint};

const DECORATION_UNIT_PX: f64 = 20.0;
const BODY_LENGTH_PX: f64 = 46.0;
const BODY_HALF_HEIGHT_PX: f64 = 15.0;
const BODY_TEXT_PADDING_PX: f64 = 7.0;
const BODY_NOSE_PX: f64 = 16.0;
const BODY_NOTCH_PX: f64 = 13.0;
const HEAD_LENGTH_PX: f64 = 26.0;
const HEAD_HALF_SPREAD_PX: f64 = 17.0;
const CHEVRON_THICKNESS_PX: f64 = 7.0;
const CONNECTOR_DASH_PX: [f64; 2] = [10.0, 7.0];

pub fn follow_task_paint(assume: bool, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(&[rear, .., tip]) = feature.geometry.as_line().map(Vec::as_slice) else {
        return Vec::new();
    };
    let span = segment_length(rear, tip);
    if span == 0.0 {
        return Vec::new();
    }
    let (ux, uy) = ((tip[0] - rear[0]) / span, (tip[1] - rear[1]) / span);
    let (nx, ny) = (-uy, ux);
    let unit = feature
        .props
        .decoration_size
        .unwrap_or(DECORATION_UNIT_PX * context.resolution);
    let px = |n: f64| (n * unit) / DECORATION_UNIT_PX;
    let at = |along: f64, across: f64| {
        [
            rear[0] + ux * along + nx * across,
            rear[1] + uy * along + ny * across,
        ]
    };

    let designation = feature.designation().trim();
    let text_scale = scale_of(feature, context);
    let text_map = text_width(designation, FONT, text_scale) * context.resolution;
    let usable_start = if assume { 0.0 } else { px(BODY_NOTCH_PX) };
    let body_length =
        px(BODY_LENGTH_PX).max(usable_start + text_map + px(2.0 * BODY_TEXT_PADDING_PX));
    let half = px(BODY_HALF_HEIGHT_PX);
    let nose = at(body_length + px(BODY_NOSE_PX), 0.0);

    let color = line_color_of(feature);
    let stroke = line_stroke(color);
    let mut body = vec![
        at(0.0, half),
        at(body_length, half),
        nose,
        at(body_length, -half),
        at(0.0, -half),
    ];
    if !assume {
        body.push(at(px(BODY_NOTCH_PX), 0.0));
    }
    body.push(body[0]);
    let mut paints = vec![Paint::stroke(Geom::LineString(body), stroke.clone())];

    let head_length = px(HEAD_LENGTH_PX);
    let head_base = [tip[0] - ux * head_length, tip[1] - uy * head_length];
    if (head_base[0] - nose[0]) * ux + (head_base[1] - nose[1]) * uy > 0.0 {
        let connector = if assume {
            stroke.clone().dashed(&CONNECTOR_DASH_PX)
        } else {
            stroke.clone()
        };
        paints.push(Paint::stroke(
            Geom::LineString(vec![nose, head_base]),
            connector,
        ));
    }

    let spread = px(HEAD_HALF_SPREAD_PX);
    let back_left = [head_base[0] + nx * spread, head_base[1] + ny * spread];
    let back_right = [head_base[0] - nx * spread, head_base[1] - ny * spread];
    paints.push(if assume {
        let thickness = px(CHEVRON_THICKNESS_PX);
        let inner = |p: P| [p[0] - ux * thickness, p[1] - uy * thickness];
        Paint::stroke(
            Geom::LineString(vec![
                back_left,
                tip,
                back_right,
                inner(back_right),
                inner(tip),
                inner(back_left),
                back_left,
            ]),
            stroke,
        )
    } else {
        Paint::fill_stroke(
            Geom::Polygon(vec![vec![tip, back_left, back_right, tip]]),
            Fill::new(color),
            stroke,
        )
    });

    if !designation.is_empty() {
        paints.push(centered_label(
            at((usable_start + body_length) / 2.0, 0.0),
            designation.to_owned(),
            FONT,
            text_scale,
            Some(upright_rotation(rear, tip)),
        ));
    }
    paints
}
