use crate::milgraphics::reference::core::js::round;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::label_fit::label_gap_px;
use crate::milgraphics::reference::symbology::paint_functions::{
    axis_rotation, centered_label, label_text, scale_of,
};
use crate::milgraphics::reference::symbology::style::{FONT, line_stroke};
use crate::milgraphics::reference::types::{
    Align, Baseline, Color, Context, Feature, Fill, Geom, Paint, Painter, Text, TextKind,
};

const ACTIVE_MANEUVER_AMBER: Color = Color::rgb(0xFF, 0xC0, 0);
const LAUNCH_AREA: Color = Color::rgb(255, 155, 0);
const DEFENDED_AREA: Color = Color::rgb(85, 119, 136);
const RADAR_SEARCH: Color = Color::rgb(51, 136, 136);
const FILL_OPACITY: f64 = 0.25;
const AXIS_BLOCK_GAP_PX: f64 = 10.0;
const MILS_PER_TURN: f64 = 6400.0;

fn filled_area(geometry: &Geom, color: Color, fill: Color) -> Paint {
    let stroke = line_stroke(color);
    match geometry {
        Geom::Polygon(_) => Paint::fill_stroke(
            geometry.clone(),
            Fill::new(fill.with_opacity(FILL_OPACITY)),
            stroke,
        ),
        _ => Paint::stroke(geometry.clone(), stroke),
    }
}

pub fn launch_area_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    vec![filled_area(&feature.geometry, LAUNCH_AREA, LAUNCH_AREA)]
}

pub fn defended_area_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    vec![filled_area(&feature.geometry, DEFENDED_AREA, DEFENDED_AREA)]
}

pub fn active_maneuver_area_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    vec![Paint::stroke(
        feature.geometry.clone(),
        line_stroke(ACTIVE_MANEUVER_AMBER),
    )]
}

pub fn cued_acquisition_doctrine_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    vec![filled_area(&feature.geometry, Color::WHITE, DEFENDED_AREA)]
}

pub fn radar_search_doctrine_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let members = feature.geometry.members();
    let mut paints: Vec<Paint> = members
        .iter()
        .filter(|member| member.as_point().is_none())
        .map(|member| filled_area(member, RADAR_SEARCH, RADAR_SEARCH))
        .collect();
    let designation = feature.designation().trim();
    if let Some(at) = members.iter().find_map(Geom::as_point)
        && !designation.is_empty()
    {
        paints.push(centered_label(
            at,
            designation.to_owned(),
            FONT,
            scale_of(feature, context),
            Some(axis_rotation(&feature.with_geometry(Geom::Point(at)))),
        ));
    }
    paints
}

pub fn with_axis_amplifiers(base: Painter, feature: &Feature, context: &Context) -> Vec<Paint> {
    let mut paints = base(feature, context);
    paints.extend(axis_amplifier(feature, context));
    paints
}

fn axis_amplifier(feature: &Feature, context: &Context) -> Option<Paint> {
    let bounds = feature.bounds?;
    let share = if feature.name == Name::TargetAreaRectangular {
        1.0
    } else {
        0.5
    };
    let mut lines: Vec<String> = [("AM", feature.props.width), ("AM1", feature.props.length)]
        .into_iter()
        .filter_map(|(field, meters)| {
            let meters = meters.filter(|&meters| meters > 0.0)?;
            Some(format!("{field} = {}", format_distance(meters * share)))
        })
        .collect();
    if let Some(rotation) = feature.props.rotation.filter(|value| value.is_finite()) {
        lines.push(if feature.name == Name::TargetAreaRectangular {
            let bearing = (-rotation).rem_euclid(360.0);
            let mils = round(bearing * MILS_PER_TURN / 360.0) % MILS_PER_TURN;
            format!("AN = {mils} mils")
        } else {
            let turned = round(rotation) as i64;
            let sign = if turned > 0 { "+" } else { "" };
            format!("AN = {sign}{turned}°")
        });
    }
    if lines.is_empty() {
        return None;
    }
    let scale = scale_of(feature, context);
    Some(Paint::text(
        [(bounds.min_x + bounds.max_x) / 2.0, bounds.min_y],
        Text {
            kind: Some(TextKind::Amplifier),
            align: Some(Align::Center),
            baseline: Some(Baseline::Top),
            offset_y_px: Some(label_gap_px(AXIS_BLOCK_GAP_PX, scale)),
            scale: Some(scale),
            ..label_text(lines.join("\n"), FONT)
        },
    ))
}

fn format_distance(meters: f64) -> String {
    if meters < 1000.0 {
        return format!("{} m", round(meters));
    }
    let km = meters / 1000.0;
    if km >= 10.0 {
        format!("{} km", round(km))
    } else {
        format!("{} km", one_decimal_half_up(km))
    }
}

fn one_decimal_half_up(value: f64) -> String {
    let rounds_to_even = value.fract() == 0.25;
    format!("{:.1}", if rounds_to_even { value + 0.05 } else { value })
}
