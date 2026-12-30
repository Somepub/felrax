use crate::milgraphics::reference::core::js::hypot;
use crate::milgraphics::reference::symbology::decorations::{
    HeadMeasure, lerp, screen_sized_arrow_head, segment_length, text_width, upright_rotation,
};
use crate::milgraphics::reference::symbology::label_fit::{
    letter_gap_clearance, letter_in_gap_scale,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    LetterGap, centered_label, line_color_of, mission_task_letter_clearance,
    mission_task_letter_in_gap_scale, scale_of_font,
};
use crate::milgraphics::reference::symbology::style::{
    CONFIGURED_LABEL_SCALE, FONT, MIN_LEGIBLE_TEXT_PX, RATIO_LOCKED_LABEL_FONT,
    RATIO_LOCKED_LABEL_FONT_PX, line_stroke,
};
use crate::milgraphics::reference::types::{Context, Feature, Fill, Geom, Line, P, Paint};

const GAP_PADDING_PX: f64 = 4.0;
const TURN_LABEL_PAD_PX: f64 = 5.0;

pub fn graphic_extent_px(feature: &Feature, context: &Context) -> f64 {
    feature.bounds.map_or(0.0, |bounds| {
        bounds.width().max(bounds.height()) / context.resolution
    })
}

fn routed_letter_scale(feature: &Feature, context: &Context, label: &str) -> f64 {
    if label.is_empty() {
        return 0.0;
    }
    letter_in_gap_scale(
        scale_of_font(feature, context, RATIO_LOCKED_LABEL_FONT_PX),
        text_width(label, RATIO_LOCKED_LABEL_FONT, 1.0),
        RATIO_LOCKED_LABEL_FONT_PX,
        graphic_extent_px(feature, context),
    )
}

fn trim_from_end(line: &[P], distance: f64) -> Line {
    let mut remaining = distance;
    let mut kept = line.to_vec();
    while let &[.., before, last] = kept.as_slice() {
        let segment = segment_length(before, last);
        kept.pop();
        if segment > remaining {
            kept.push(lerp(last, before, remaining / segment));
            break;
        }
        remaining -= segment;
    }
    kept
}

fn trim_from_start(line: &[P], distance: f64) -> Line {
    let backwards: Line = line.iter().rev().copied().collect();
    let mut kept = trim_from_end(&backwards, distance);
    kept.reverse();
    kept
}

pub fn turn_paint(label: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let color = line_color_of(feature);
    let stroke = line_stroke(color);
    let scale = if label.is_empty() {
        0.0
    } else {
        mission_task_letter_in_gap_scale(feature, context, label, false, LetterGap::Extent)
    };
    let half_gap = if scale > 0.0 {
        (text_width(label, FONT, scale) / 2.0
            + mission_task_letter_clearance(TURN_LABEL_PAD_PX, scale))
            * context.resolution
    } else {
        0.0
    };
    let members = feature.geometry.members();
    let curve: Line = members
        .iter()
        .filter_map(Geom::as_lines)
        .flatten()
        .flatten()
        .copied()
        .collect();
    let mut paints = Vec::new();
    for member in members {
        match member {
            Geom::Polygon(rings) => {
                let head = rings.first().and_then(|ring| {
                    screen_sized_arrow_head(
                        ring,
                        &curve,
                        context.arrowhead_resolution,
                        HeadMeasure::Traversed,
                    )
                });
                paints.extend(head.map(|head| {
                    Paint::fill_stroke(Geom::Polygon(vec![head]), Fill::new(color), stroke.clone())
                }));
            }
            Geom::MultiLineString(halves) => {
                for (i, half) in halves.iter().enumerate() {
                    let trimmed = match i {
                        _ if half_gap <= 0.0 => half.clone(),
                        0 => trim_from_end(half, half_gap),
                        _ => trim_from_start(half, half_gap),
                    };
                    if trimmed.len() >= 2 {
                        paints.push(Paint::stroke(Geom::LineString(trimmed), stroke.clone()));
                    }
                }
            }
            other => paints.push(Paint::stroke(other.clone(), stroke.clone())),
        }
    }
    paints
}

pub fn relief_in_place_paint(label: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(lines) = feature.geometry.as_lines().filter(|lines| lines.len() >= 4) else {
        return Vec::new();
    };
    let (&[p1, p2, ..], &[q1, q2, ..]) = (lines[0].as_slice(), lines[2].as_slice()) else {
        return Vec::new();
    };
    if segment_length(p1, p2) == 0.0 {
        return Vec::new();
    }
    let stroke = line_stroke(line_color_of(feature));
    let mut paints: Vec<Paint> = lines
        .iter()
        .take(5)
        .map(|line| Paint::stroke(Geom::LineString(line.clone()), stroke.clone()))
        .collect();
    let scale = routed_letter_scale(feature, context, label);
    let between = hypot(q1[0] - p2[0], q1[1] - p2[1]) / context.resolution;
    let fitted = scale.min((between * 0.5) / RATIO_LOCKED_LABEL_FONT_PX);
    if scale != 0.0 && RATIO_LOCKED_LABEL_FONT_PX * fitted >= MIN_LEGIBLE_TEXT_PX {
        let center = [
            (p1[0] + p2[0] + q1[0] + q2[0]) / 4.0,
            (p1[1] + p2[1] + q1[1] + q2[1]) / 4.0,
        ];
        paints.push(centered_label(
            center,
            label.to_owned(),
            RATIO_LOCKED_LABEL_FONT,
            fitted,
            Some(upright_rotation(p1, p2)),
        ));
    }
    paints
}

pub fn exfiltrate_paint(label: &str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some((route, rest)) = feature
        .geometry
        .as_lines()
        .and_then(|lines| lines.split_first())
        .filter(|(route, _)| route.len() >= 2)
    else {
        return Vec::new();
    };
    let scale = routed_letter_scale(feature, context, label);
    let half_gap_px = text_width(label, RATIO_LOCKED_LABEL_FONT, scale) / 2.0
        + letter_gap_clearance(GAP_PADDING_PX, scale, CONFIGURED_LABEL_SCALE);
    let gap_ratio = |i: usize| {
        let length = segment_length(route[i], route[i + 1]);
        if scale > 0.0 && length > 0.0 {
            (half_gap_px * context.resolution) / length
        } else {
            0.0
        }
    };
    let fits = |ratio: f64| ratio > 0.0 && ratio < 0.5;
    let searched = (route.len() - 2).max(1);
    let i = (0..searched).find(|&i| fits(gap_ratio(i))).unwrap_or(0);
    let ratio = gap_ratio(i);
    let (p1, p2) = (route[i], route[i + 1]);
    let mut outline = rest.to_vec();
    if fits(ratio) {
        let mut before = route[..=i].to_vec();
        before.push(lerp(p1, p2, 0.5 - ratio));
        let mut after = vec![lerp(p1, p2, 0.5 + ratio)];
        after.extend_from_slice(&route[i + 1..]);
        outline.extend([before, after]);
    } else {
        outline.push(route.clone());
    }
    let outline = Paint::stroke(
        Geom::MultiLineString(outline),
        line_stroke(line_color_of(feature)),
    );
    if scale == 0.0 {
        return vec![outline];
    }
    vec![
        centered_label(
            lerp(p1, p2, 0.5),
            label.to_owned(),
            RATIO_LOCKED_LABEL_FONT,
            scale,
            Some(upright_rotation(p1, p2)),
        ),
        outline,
    ]
}
