use crate::milgraphics::reference::core::js::{hypot, round, sign_or, truthy_or};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::{
    DECORATION_MIN_PX, lerp, segment_length, text_width, upright_rotation,
};
use crate::milgraphics::reference::symbology::label_fit::letter_in_gap_scale;
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{BASE_FONT_SIZE_PX, FONT, line_stroke};
use crate::milgraphics::reference::types::{Context, Feature, Geom, P, Paint};
use std::f64::consts::PI;

const BEARING_DASH_PX: [f64; 2] = [14.0, 9.0];
const LETTER_PADDING_PX: f64 = 5.0;
const MAX_GAP_SHARE: f64 = 0.7;
const NAVIGATIONAL_TICK_ANGLE_DEG: f64 = 40.0;
const NAVIGATIONAL_TICK_PX: f64 = 26.0;
const NAVIGATIONAL_TICK_MAX_SHARE: f64 = 0.35;
const RHUMB_BEARING_OFFSET_PX: f64 = 11.0;
const BOX_PADDING_PX: f64 = 5.0;
const BOX_CLEARANCE_PX: f64 = 3.0;

pub fn line_ends(feature: &Feature) -> Option<(P, P)> {
    let lines = feature.geometry.line_work();
    let path = lines.first().filter(|path| path.len() >= 2)?;
    Some((path[0], path[path.len() - 1]))
}

fn beside(from: P, to: P, across_px: f64, resolution: f64) -> Option<P> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = hypot(dx, dy);
    if length == 0.0 {
        return None;
    }
    let across = across_px * resolution;
    Some([
        from[0] + dx * 0.5 + (-dy / length) * across,
        from[1] + dy * 0.5 + (dx / length) * across,
    ])
}

pub fn navigational_line_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some((from, to)) = line_ends(feature) else {
        return Vec::new();
    };
    let length = segment_length(from, to);
    if length == 0.0 {
        return Vec::new();
    }
    let resolution = context.resolution;
    let (ux, uy) = ((to[0] - from[0]) / length, (to[1] - from[1]) / length);
    let stroke = line_stroke(line_color_of(feature));
    let leg = |a: P, b: P| Paint::stroke(Geom::LineString(vec![a, b]), stroke.clone());
    let mut paints = vec![leg(from, to)];
    let unit = feature
        .props
        .decoration_size
        .unwrap_or(NAVIGATIONAL_TICK_PX * resolution);
    let tick_px = (unit / resolution).min((length / resolution) * NAVIGATIONAL_TICK_MAX_SHARE);
    if tick_px < DECORATION_MIN_PX {
        return paints;
    }
    let tick = tick_px * resolution;
    let (sin, cos) = ((NAVIGATIONAL_TICK_ANGLE_DEG * PI) / 180.0).sin_cos();
    let (tx, ty) = (ux * cos - uy * sin, ux * sin + uy * cos);
    paints.push(leg(from, [from[0] + tx * tick, from[1] + ty * tick]));
    paints.push(leg(to, [to[0] - tx * tick, to[1] - ty * tick]));
    paints
}

pub fn bearing_line_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some((from, to)) = line_ends(feature) else {
        return Vec::new();
    };
    let letter = name.label();
    let mut stroke = line_stroke(line_color_of(feature));
    if name == Name::BearingLineAcousticAmbiguous {
        stroke = stroke.dashed(&BEARING_DASH_PX);
    }
    let leg = |a: P, b: P| Paint::stroke(Geom::LineString(vec![a, b]), stroke.clone());
    let resolution = context.resolution;
    let length = segment_length(from, to);
    let scale = letter_in_gap_scale(
        scale_of(feature, context),
        text_width(letter, FONT, 1.0),
        BASE_FONT_SIZE_PX,
        length / resolution,
    );
    if scale == 0.0 {
        return vec![leg(from, to)];
    }
    let (ux, uy) = (
        ((to[0] - from[0]) / length).abs(),
        ((to[1] - from[1]) / length).abs(),
    );
    let reach_px = ux * (text_width(letter, FONT, scale) / 2.0)
        + uy * (BASE_FONT_SIZE_PX / 2.0) * scale
        + LETTER_PADDING_PX * scale;
    let share = (reach_px * resolution).min((length * MAX_GAP_SHARE) / 2.0) / length;
    vec![
        leg(from, lerp(from, to, 0.5 - share)),
        leg(lerp(from, to, 0.5 + share), to),
        centered_label(lerp(from, to, 0.5), letter, FONT, scale, Some(0.0)),
    ]
}

fn rhumb_bearing(from: P, to: P) -> String {
    let degrees = ((to[0] - from[0]).atan2(to[1] - from[1]) * 180.0) / PI;
    format!("{:03}", round((degrees + 360.0) % 360.0) % 360.0)
}

pub fn rhumb_line_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some((from, to)) = line_ends(feature) else {
        return Vec::new();
    };
    let resolution = context.resolution;
    let stroke = line_stroke(line_color_of(feature));
    let mut paints = vec![Paint::stroke(
        Geom::LineString(vec![from, to]),
        stroke.clone(),
    )];
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let north_sign = sign_or(if dx != 0.0 { dx } else { dy }, 1.0);
    let scale = scale_of(feature, context);
    let bearing_px = RHUMB_BEARING_OFFSET_PX * scale * north_sign;
    if let Some(at) = beside(from, to, bearing_px, resolution) {
        paints.push(centered_label(
            at,
            rhumb_bearing(from, to),
            FONT,
            scale,
            Some(upright_rotation(from, to)),
        ));
    }
    let designation = feature.designation();
    if designation.is_empty() {
        return paints;
    }
    let half_w_px = text_width(designation, FONT, scale) / 2.0 + BOX_PADDING_PX * scale;
    let half_h_px = BASE_FONT_SIZE_PX * scale * 0.5 + BOX_PADDING_PX * scale;
    let length = truthy_or(Some(hypot(dx, dy)), 1.0);
    let support_px = (-dy / length).abs() * half_w_px + (dx / length).abs() * half_h_px;
    let offset_px = support_px + BOX_CLEARANCE_PX * scale;
    if let Some(at) = beside(from, to, -offset_px * north_sign, resolution) {
        let (half_w, half_h) = (half_w_px * resolution, half_h_px * resolution);
        let corner = |x: f64, y: f64| [at[0] + x * half_w, at[1] + y * half_h];
        paints.push(Paint::stroke(
            Geom::Polygon(vec![vec![
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
                corner(-1.0, -1.0),
            ]]),
            stroke,
        ));
        paints.push(centered_label(
            at,
            designation.to_owned(),
            FONT,
            scale,
            None,
        ));
    }
    paints
}
