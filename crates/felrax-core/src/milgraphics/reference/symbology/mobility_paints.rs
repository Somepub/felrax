use crate::milgraphics::reference::core::js::truthy_or;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::dash_fit::stroke_parts;
use crate::milgraphics::reference::symbology::decorations::{lerp, segment_length};
use crate::milgraphics::reference::symbology::paint_functions::line_color_of;
use crate::milgraphics::reference::symbology::style::{LINE_WIDTH, line_stroke};
use crate::milgraphics::reference::types::{Cap, Color, Context, Feature, Geom, P, Paint, Stroke};

pub fn passage_lane_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    let centered = feature
        .geometry
        .as_lines()
        .and_then(|lines| lines.get(1))
        .is_some_and(|center| center.len() >= 2);
    if !centered {
        return Vec::new();
    }
    vec![Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature)),
    )]
}

const BAR_FROM: f64 = 0.1;
const BAR_TO: f64 = 0.9;
const BAR_WIDTH_PX: f64 = 12.0;
const BAR_SHARE: f64 = 0.057;
const BAR_MIN_MULTIPLE: f64 = 2.0;

fn blade_leg(name: Name, vee: &[P]) -> Option<([P; 2], Option<P>)> {
    let &[first, apex, ..] = vee else {
        return None;
    };
    let end = vee.get(2).copied();
    match name {
        Name::FieldsOfFire | Name::FinalProtectiveFireLeft => Some(([first, apex], end)),
        Name::FinalProtectiveFireRight => Some(([end.unwrap_or(first), apex], Some(first))),
        _ => None,
    }
}

fn blade_paint([a, b]: [P; 2], other: Option<P>, color: Color, context: &Context) -> Paint {
    let length = segment_length(a, b);
    let width_px = (LINE_WIDTH * BAR_MIN_MULTIPLE)
        .max(BAR_WIDTH_PX.min(length / context.resolution * BAR_SHARE));
    let divisor = truthy_or(Some(length), 1.0);
    let mut normal = [-(b[1] - a[1]) / divisor, (b[0] - a[0]) / divisor];
    if other
        .is_some_and(|other| (other[0] - b[0]) * normal[0] + (other[1] - b[1]) * normal[1] < 0.0)
    {
        normal = normal.map(|axis| -axis);
    }
    let shift = ((width_px - LINE_WIDTH).max(0.0) / 2.0) * context.resolution;
    let inside = |p: P| [p[0] + normal[0] * shift, p[1] + normal[1] * shift];
    Paint::stroke(
        Geom::LineString(vec![
            inside(lerp(a, b, BAR_FROM)),
            inside(lerp(a, b, BAR_TO)),
        ]),
        Stroke::new(color, width_px).cap(Cap::Butt),
    )
}

pub fn fields_of_fire_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(lines) = feature.geometry.as_lines() else {
        return Vec::new();
    };
    let color = line_color_of(feature);
    let mut paints = stroke_parts(name, lines, &line_stroke(color), 0);
    if let Some((leg, other)) = lines.first().and_then(|vee| blade_leg(name, vee)) {
        paints.push(blade_paint(leg, other, color, context));
    }
    paints
}
