use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::{DECORATION_MIN_PX, segment_length};
use crate::milgraphics::reference::symbology::maritime_line_paints::line_ends;
use crate::milgraphics::reference::symbology::paint_functions::line_color_of;
use crate::milgraphics::reference::symbology::style::line_stroke;
use crate::milgraphics::reference::types::{Context, Feature, Geom, Line, Paint};

struct Proportions {
    body_px: f64,
    head_length: f64,
    head_half: f64,
}

const MOVING: Proportions = Proportions {
    body_px: 13.0,
    head_length: 2.28,
    head_half: 1.55,
};
const HALTED: Proportions = Proportions {
    body_px: 14.0,
    head_length: 1.68,
    head_half: 1.68,
};

pub fn convoy_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some((from, to)) = line_ends(feature) else {
        return Vec::new();
    };
    let length = segment_length(from, to);
    if length == 0.0 {
        return Vec::new();
    }
    let halted = name == Name::HaltedConvoy;
    let shape = if halted { HALTED } else { MOVING };
    let body = feature
        .props
        .decoration_size
        .unwrap_or(shape.body_px * context.resolution)
        .min(length / (shape.head_length + 1.0));
    let run =
        |line: Line| Paint::stroke(Geom::LineString(line), line_stroke(line_color_of(feature)));
    if body / context.resolution < DECORATION_MIN_PX {
        return vec![run(vec![from, to])];
    }
    let u = [(to[0] - from[0]) / length, (to[1] - from[1]) / length];
    let at = |along: f64, across: f64| {
        [
            from[0] + u[0] * along - u[1] * across,
            from[1] + u[1] * along + u[0] * across,
        ]
    };
    let head = body * shape.head_half;
    let neck = length - body * shape.head_length;
    if halted {
        vec![
            run(vec![
                at(0.0, body),
                at(neck, body),
                at(neck, -body),
                at(0.0, -body),
                at(0.0, body),
            ]),
            run(vec![
                at(neck, 0.0),
                at(length, head),
                at(length, -head),
                at(neck, 0.0),
            ]),
        ]
    } else {
        vec![run(vec![
            at(0.0, body),
            at(neck, body),
            at(neck, head),
            at(length, 0.0),
            at(neck, -head),
            at(neck, -body),
            at(0.0, -body),
            at(0.0, body),
        ])]
    }
}
