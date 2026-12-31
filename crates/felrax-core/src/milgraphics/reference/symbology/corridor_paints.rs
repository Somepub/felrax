use crate::milgraphics::reference::core::js::round;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::{
    lerp, path_length, segment_length, text_width,
};
use crate::milgraphics::reference::symbology::label_fit::{cap_label_to_span, widest_line};
use crate::milgraphics::reference::symbology::paint_functions::{
    as_amplifier, centered_label, full_label, ground_pixels, label_text, legible_designation,
    line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{
    BASE_FONT_SIZE_PX, FONT, graphic_label_scale, line_stroke,
};
use crate::milgraphics::reference::types::{
    Align, Baseline, Context, Feature, Geom, P, Paint, Text,
};
use std::f64::consts::{FRAC_PI_2, PI};

const ACP_FALLBACK_RADIUS_PX: f64 = 12.0 * 0.95;
const ACP_TEXT_FRACTION: f64 = 0.8;
const ACP_PADDING_PX: f64 = 4.0;
const INFO_BLOCK_GAP_PX: f64 = 14.0;
const LEG_LABEL_HEIGHT_SHARE: f64 = 0.7;
const LINE_SPACING: f64 = 1.2;

fn format_distance(meters: f64) -> String {
    if meters < 1000.0 {
        return format!("{} m", round(meters));
    }
    let km = meters / 1000.0;
    if km >= 10.0 {
        format!("{} km", round(km))
    } else if km.fract() == 0.25 {
        format!("{:.1} km", km + 0.05)
    } else {
        format!("{km:.1} km")
    }
}

fn control_point_scale(circle_radius_px: Option<f64>, base: f64, proportional: f64) -> f64 {
    let width = text_width("ACP", FONT, 1.0);
    let Some(radius) = circle_radius_px else {
        let room = ACP_FALLBACK_RADIUS_PX * base * 2.5 - ACP_PADDING_PX;
        return base.min(room / width).max(0.0);
    };
    let room = (radius * 2.0 * ACP_TEXT_FRACTION - ACP_PADDING_PX).max(0.0);
    proportional
        .min(room / width)
        .max(0.0)
        .min(room / (2.0 * LINE_SPACING * BASE_FONT_SIZE_PX))
}

fn info_block_paint(
    coords: &[P],
    lines: &[String],
    scale: f64,
    radius_px: f64,
    context: &Context,
) -> Paint {
    let resolution = context.resolution;
    let start = coords[0];
    let end = coords.get(1).copied().unwrap_or(start);
    let (dx, dy) = ((end[0] - start[0]).abs(), (end[1] - start[1]).abs());
    let length = segment_length(start, end);
    let mid = [(start[0] + end[0]) / 2.0, (start[1] + end[1]) / 2.0];
    let radius = radius_px * resolution;
    let half_width = (widest_line(lines, FONT, scale) / 2.0) * resolution;
    let half_height =
        (lines.len() as f64 * BASE_FONT_SIZE_PX * LINE_SPACING * scale * resolution) / 2.0;
    let gap = INFO_BLOCK_GAP_PX * scale * resolution;
    let (at, align, baseline) = if length == 0.0 || dy <= dx {
        let (cos, tan) = if length == 0.0 {
            (1.0, 0.0)
        } else {
            (dx / length, dy / dx)
        };
        (
            [mid[0], mid[1] + radius / cos + half_width * tan + gap],
            Align::Center,
            Baseline::Bottom,
        )
    } else {
        let (sin, cot) = (dy / length, dx / dy);
        (
            [mid[0] - radius / sin - half_height * cot - gap, mid[1]],
            Align::Right,
            Baseline::Middle,
        )
    };
    as_amplifier(Paint::text(
        at,
        Text {
            scale: Some(scale),
            align: Some(align),
            baseline: Some(baseline),
            ..label_text(lines.join("\n"), FONT)
        },
    ))
}

pub fn air_corridor_label_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = feature.geometry.as_points().filter(|line| !line.is_empty()) else {
        return Vec::new();
    };
    let resolution = context.resolution;
    let text = full_label(name, feature.designation());
    let base_scale = scale_of(feature, context);
    let circle_radius_px = feature
        .graphic_size
        .filter(|&size| size > 0.0)
        .map(|size| ground_pixels(size, feature, context));
    let radius_px = circle_radius_px.unwrap_or(ACP_FALLBACK_RADIUS_PX);
    let leg_width_px = radius_px * 2.0;
    let height_cap = (leg_width_px * LEG_LABEL_HEIGHT_SHARE) / BASE_FONT_SIZE_PX;
    let legs: Vec<(f64, f64)> = coords
        .windows(2)
        .map(|pair| {
            let clear = segment_length(pair[0], pair[1]) / resolution - leg_width_px;
            let cap = if clear > 0.0 {
                cap_label_to_span(&text, FONT, base_scale, clear)
            } else {
                0.0
            };
            (clear, cap)
        })
        .collect();
    let designation_scale = legs
        .iter()
        .map(|&(_, cap)| cap)
        .reduce(f64::max)
        .map_or(base_scale, |cap| height_cap.min(cap));

    let mut paints = Vec::new();
    let corridor_name = feature.designation().trim();
    if !corridor_name.is_empty() {
        let mut lines = vec![format!("NAME:       {corridor_name}")];
        if let Some(width) = feature.props.width.filter(|&width| width != 0.0) {
            lines.push(format!("WIDTH:      {}", format_distance(width)));
        }
        let ceiling = if designation_scale > 0.0 {
            designation_scale
        } else {
            height_cap.min(base_scale)
        };
        let scale = ceiling.min(cap_label_to_span(
            &lines.join("\n"),
            FONT,
            base_scale,
            path_length(coords) / resolution,
        ));
        paints.push(info_block_paint(coords, &lines, scale, radius_px, context));
    }

    let proportional =
        graphic_label_scale(feature.graphic_size, feature.drawing_resolution, resolution);
    let acp_scale = control_point_scale(circle_radius_px, base_scale, proportional);
    let control_point = |index: usize| Paint {
        stroke: Some(line_stroke(line_color_of(feature))),
        ..centered_label(
            coords[index],
            format!("ACP\n{}", index + 1),
            FONT,
            acp_scale,
            None,
        )
    };
    for (i, (pair, &(clear, cap))) in coords.windows(2).zip(&legs).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        if designation_scale > 0.0 && cap >= designation_scale {
            let (shown, scale) =
                legible_designation(text.clone(), name.label(), designation_scale, FONT, clear);
            if !shown.is_empty() && scale <= height_cap {
                let mut rotation = -(b[1] - a[1]).atan2(b[0] - a[0]);
                if !(-FRAC_PI_2..=FRAC_PI_2).contains(&rotation) {
                    rotation += PI;
                }
                paints.push(centered_label(
                    lerp(a, b, 0.5),
                    shown,
                    FONT,
                    scale,
                    Some(rotation),
                ));
            }
        }
        paints.push(control_point(i));
    }
    paints.push(control_point(coords.len() - 1));
    paints
}

pub fn air_corridor_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    let stroke = line_stroke(line_color_of(feature));
    feature
        .geometry
        .members()
        .iter()
        .filter(|member| !matches!(member, Geom::Point(_) | Geom::MultiPoint(_)))
        .map(|member| Paint::stroke(member.clone(), stroke.clone()))
        .collect()
}
