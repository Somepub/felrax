use crate::milgraphics::reference::core::js::hypot;
use crate::milgraphics::reference::graphics::explosives_readiness::bar_symbol_dashes;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::dash_fit::stroke_parts;
use crate::milgraphics::reference::symbology::decorations::{lerp, segment_length, text_width};
use crate::milgraphics::reference::symbology::label_fit::{
    letter_gap_clearance, letter_in_gap_scale,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, ground_pixels, line_color_of, mission_task_letter_clearance,
    mission_task_letter_scale,
};
use crate::milgraphics::reference::symbology::style::{
    BASE_FONT_SIZE_PX, CAP_HEIGHT_FRACTION, CONFIGURED_LABEL_SCALE, FONT, MAX_GRAPHIC_LABEL_SCALE,
    RATIO_LOCKED_LABEL_FONT, RATIO_LOCKED_LABEL_FONT_PX, RATIO_LOCKED_LABEL_FRACTION, line_stroke,
};
use crate::milgraphics::reference::types::{Context, Feature, Fill, Geom, Line, P, Paint, Stroke};

const CROSSED_HALF_WIDTH_PX: f64 = 50.0;
const CROSSED_HASH_DASH_PX: [f64; 2] = [12.0, 8.0];
const CROSSED_LABEL_CLEARANCE_PX: f64 = 7.0;

fn crossed_label_scale(half_width_px: f64) -> f64 {
    (CONFIGURED_LABEL_SCALE * RATIO_LOCKED_LABEL_FRACTION * half_width_px) / BASE_FONT_SIZE_PX
}

fn crossed_letter_scale(feature: &Feature, context: &Context, label: &str) -> f64 {
    let half_px = feature
        .graphic_size
        .filter(|&size| size > 0.0)
        .map_or(CROSSED_HALF_WIDTH_PX, |size| {
            ground_pixels(size, feature, context)
        });
    letter_in_gap_scale(
        crossed_label_scale(half_px.min(CROSSED_HALF_WIDTH_PX)),
        text_width(label, RATIO_LOCKED_LABEL_FONT, 1.0),
        RATIO_LOCKED_LABEL_FONT_PX,
        2.0 * half_px,
    )
}

fn hash_stroke(feature: &Feature, hashed: bool) -> Stroke {
    let stroke = line_stroke(line_color_of(feature));
    if hashed {
        stroke.dashed(&CROSSED_HASH_DASH_PX)
    } else {
        stroke
    }
}

fn stroked(line: Line, stroke: &Stroke) -> Paint {
    Paint::stroke(Geom::LineString(line), stroke.clone())
}

fn box_exit(half: f64, direction: f64) -> f64 {
    if direction.abs() > 1e-9 {
        half / direction.abs()
    } else {
        f64::INFINITY
    }
}

pub fn crossed_mission_task_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(lines) = feature.geometry.as_lines().filter(|lines| lines.len() >= 2) else {
        return Vec::new();
    };
    let &[a0, a1, ..] = lines[0].as_slice() else {
        return Vec::new();
    };
    let label = name.label();
    let hashed_arms = match name {
        Name::Suppress => 2,
        Name::Neutralize => 1,
        _ => 0,
    };
    let [cx, cy] = feature
        .graphic_center
        .unwrap_or([(a0[0] + a1[0]) / 2.0, (a0[1] + a1[1]) / 2.0]);
    let scale = crossed_letter_scale(feature, context, label);
    let half_w = (text_width(label, RATIO_LOCKED_LABEL_FONT, scale) / 2.0) * context.resolution;
    let half_h =
        ((RATIO_LOCKED_LABEL_FONT_PX * scale * CAP_HEIGHT_FRACTION) / 2.0) * context.resolution;
    let clearance = letter_gap_clearance(
        CROSSED_LABEL_CLEARANCE_PX,
        scale,
        crossed_label_scale(CROSSED_HALF_WIDTH_PX),
    ) * context.resolution;
    let mut paints = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let stroke = hash_stroke(feature, i < hashed_arms);
        if i >= 2 {
            paints.push(stroked(line.clone(), &stroke));
            continue;
        }
        let &[start, end, ..] = line.as_slice() else {
            continue;
        };
        let length = segment_length(start, end);
        if length == 0.0 {
            continue;
        }
        let ux = (end[0] - start[0]) / length;
        let uy = (end[1] - start[1]) / length;
        let gap = box_exit(half_w, ux).min(box_exit(half_h, uy)) + clearance;
        if scale == 0.0 || !gap.is_finite() || gap * 2.0 >= length {
            paints.push(stroked(vec![start, end], &stroke));
            continue;
        }
        paints.push(stroked(
            vec![start, [cx - ux * gap, cy - uy * gap]],
            &stroke,
        ));
        paints.push(stroked(vec![[cx + ux * gap, cy + uy * gap], end], &stroke));
    }
    paints
}

pub fn crossed_mission_task_label_paint(
    name: Name,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let label = name.label();
    let Some(at) = feature.geometry.as_point().filter(|_| !label.is_empty()) else {
        return Vec::new();
    };
    let scale = crossed_letter_scale(feature, context, label);
    if scale == 0.0 {
        return Vec::new();
    }
    vec![centered_label(
        at,
        label,
        RATIO_LOCKED_LABEL_FONT,
        scale,
        None,
    )]
}

pub fn defeat_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    let rings = feature.geometry.filled_rings();
    if rings.is_empty() {
        return Vec::new();
    }
    vec![Paint::fill(
        Geom::MultiPolygon(rings),
        Fill::new(line_color_of(feature)),
    )]
}

pub fn bar_symbol_paint(name: Name, feature: &Feature, _context: &Context) -> Vec<Paint> {
    let Some(bars) = feature.geometry.as_lines().filter(|bars| bars.len() >= 2) else {
        return Vec::new();
    };
    let dashes = bar_symbol_dashes(name).unwrap_or_default();
    bars.iter()
        .enumerate()
        .map(|(i, bar)| {
            let dashed = dashes.get(i).copied().unwrap_or(false);
            stroked(bar.clone(), &hash_stroke(feature, dashed))
        })
        .collect()
}

const PURSUIT_GAP_PADDING_PX: f64 = 4.0;

pub fn pursuit_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some((run, rest)) = feature
        .geometry
        .as_lines()
        .and_then(|lines| lines.split_first())
    else {
        return Vec::new();
    };
    let label = name.label();
    let stroke = line_stroke(line_color_of(feature));
    let mut paints = Vec::new();
    if let &[a, b] = run.as_slice() {
        let length = segment_length(a, b);
        let scale = mission_task_letter_scale(name, feature, context);
        let half_gap = (text_width(label, FONT, scale) / 2.0
            + mission_task_letter_clearance(PURSUIT_GAP_PADDING_PX, scale))
            * context.resolution;
        if scale > 0.0 && length > 2.0 * half_gap {
            let [x, y] = lerp(a, b, 0.5);
            let ux = (b[0] - a[0]) / length;
            let uy = (b[1] - a[1]) / length;
            let before = [x - ux * half_gap, y - uy * half_gap];
            let after = [x + ux * half_gap, y + uy * half_gap];
            paints.push(stroked(vec![a, before], &stroke));
            paints.push(stroked(vec![after, b], &stroke));
        } else {
            paints.push(stroked(run.clone(), &stroke));
        }
    }
    paints.extend(rest.iter().map(|line| stroked(line.clone(), &stroke)));
    paints
}

pub fn advance_to_contact_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    feature.geometry.as_lines().map_or_else(Vec::new, |lines| {
        stroke_parts(
            Name::AdvanceToContact,
            lines,
            &line_stroke(line_color_of(feature)),
            0,
        )
    })
}

const SIDE_ARROW_GAP_RATIO: f64 = 0.12;

fn perpendicular_shift(from: P, to: P, sign: f64, gap: f64) -> P {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = hypot(dx, dy);
    if length == 0.0 {
        return [0.0, 0.0];
    }
    [((sign * -dy) / length) * gap, ((sign * dx) / length) * gap]
}

pub fn movement_to_contact_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    let Some(lines) = feature.geometry.as_lines() else {
        return Vec::new();
    };
    let [upper, lower, ..] = lines.as_slice() else {
        return Vec::new();
    };
    let (&[tip, upper_wing, _, upper_fin], &[lower_fin, _, lower_wing, lower_tip]) =
        (upper.as_slice(), lower.as_slice())
    else {
        return Vec::new();
    };
    let gap = SIDE_ARROW_GAP_RATIO * (segment_length(tip, lerp(upper_fin, lower_fin, 0.5)) / 2.0);
    let upper_shift = perpendicular_shift(upper_wing, tip, 1.0, gap);
    let lower_shift = perpendicular_shift(lower_wing, lower_tip, -1.0, gap);
    let stroke = line_stroke(line_color_of(feature));
    lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let [dx, dy] = match i {
                2 | 3 => upper_shift,
                4 | 5 => lower_shift,
                _ => [0.0, 0.0],
            };
            let shifted = line.iter().map(|[x, y]| [x + dx, y + dy]).collect();
            stroked(shifted, &stroke)
        })
        .collect()
}

const BDZ_SCALE_DIVISOR: f64 = 45.0;
const BDZ_MIN_SCALE: f64 = 0.1;

pub fn base_defense_zone_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(at) = feature.geometry.as_point() else {
        return Vec::new();
    };
    let radius_px = feature
        .graphic_size
        .filter(|&size| size > 0.0)
        .map_or(0.0, |size| ground_pixels(size, feature, context));
    let scale = (radius_px / BDZ_SCALE_DIVISOR).clamp(BDZ_MIN_SCALE, MAX_GRAPHIC_LABEL_SCALE);
    vec![centered_label(at, "BDZ", FONT, scale, None)]
}
