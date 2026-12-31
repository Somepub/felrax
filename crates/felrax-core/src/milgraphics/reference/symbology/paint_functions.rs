use crate::milgraphics::reference::core::amplifiers::takes_identity_color;
use crate::milgraphics::reference::core::families::is_ratio_locked_task;
use crate::milgraphics::reference::core::js::hypot;
use crate::milgraphics::reference::core::mercator::{
    ground_length, latitude_from_mercator_y, projected_length,
};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::dash_fit::{PLANNED_DASH_PX, stroke_parts};
use crate::milgraphics::reference::symbology::decorations::{
    center_segment_index, crenellated_path, cut_arc_at_label, lerp, obstacle_tooth_size,
    offset_above, path_length, segment_length, text_width, upright_flipped, upright_rotation,
};
use crate::milgraphics::reference::symbology::label_fit::{
    cap_label_to_graphic, held_text_scale, label_gap_px, letter_gap_clearance, letter_in_gap_scale,
    positive, widest_line,
};
use crate::milgraphics::reference::symbology::style::{
    BASE_FONT_SIZE_PX, CAP_HEIGHT_FRACTION, CONFIGURED_LABEL_SCALE, CONTAIN_TIC_COUNT, ENEMY, FONT,
    HALO_WIDTH, MAX_GRAPHIC_LABEL_SCALE, MIN_LEGIBLE_TEXT_PX, RATIO_LOCKED_LABEL_FONT, line_stroke,
    ratio_locked_label_scale,
};
use crate::milgraphics::reference::types::{
    Align, Baseline, Bounds, Cap, Color, Context, Feature, Fill, Font, Geom, Halo, Join, P, Paint,
    Text, TextKind,
};
use std::f64::consts::PI;

fn without_text(paint: &Paint) -> Option<Paint> {
    (paint.stroke.is_some() || paint.fill.is_some() || paint.circle.is_some()).then(|| Paint {
        text: None,
        ..paint.clone()
    })
}

pub fn as_amplifier(mut paint: Paint) -> Paint {
    if let Some(text) = &mut paint.text {
        text.kind = Some(TextKind::Amplifier);
    }
    paint
}

fn rendered_px(text: &Text) -> f64 {
    let px = text.font.px * text.scale.unwrap_or(1.0);
    if px.is_finite() { px } else { 0.0 }
}

pub fn with_legible_text(paints: Vec<Paint>) -> Vec<Paint> {
    with_proportionate_amplifiers(paints)
        .into_iter()
        .filter_map(|paint| match &paint.text {
            Some(text) if rendered_px(text) < MIN_LEGIBLE_TEXT_PX => without_text(&paint),
            _ => Some(paint),
        })
        .collect()
}

pub fn with_proportionate_amplifiers(paints: Vec<Paint>) -> Vec<Paint> {
    let mut main_px: Option<f64> = None;
    let mut amplifiers = false;
    for text in paints.iter().filter_map(|paint| paint.text.as_ref()) {
        if text.text.trim().is_empty() {
            continue;
        }
        if text.kind == Some(TextKind::Amplifier) {
            amplifiers = true;
        } else {
            main_px = Some(main_px.unwrap_or(0.0).max(rendered_px(text)));
        }
    }
    let Some(main_px) = main_px.filter(|_| amplifiers) else {
        return paints;
    };
    let legible = main_px >= MIN_LEGIBLE_TEXT_PX;
    paints
        .into_iter()
        .filter_map(|mut paint| {
            if !paint.is_amplifier() {
                return Some(paint);
            }
            if !legible {
                return without_text(&paint);
            }
            if let Some(text) = &mut paint.text {
                let px = rendered_px(text);
                if px > main_px {
                    let ratio = main_px / px;
                    text.scale = Some(text.scale.unwrap_or(1.0) * ratio);
                    text.offset_x_px = text.offset_x_px.map(|offset| offset * ratio);
                    text.offset_y_px = text.offset_y_px.map(|offset| offset * ratio);
                }
            }
            Some(paint)
        })
        .collect()
}

pub fn with_unobscured_names(paints: Vec<Paint>, context: &Context) -> Vec<Paint> {
    let mut paints = without_covering_amplifiers(paints, context);
    for paint in &mut paints {
        if paint.text.is_some() && !paint.is_amplifier() && paint.z_index.is_none() {
            paint.z_index = Some(1.0);
        }
    }
    paints
}

fn without_covering_amplifiers(paints: Vec<Paint>, context: &Context) -> Vec<Paint> {
    let boxes: Vec<Option<[P; 4]>> = paints
        .iter()
        .map(|paint| text_box(paint, context))
        .collect();
    let names: Vec<[P; 4]> = boxes
        .iter()
        .zip(&paints)
        .filter(|(_, paint)| !paint.is_amplifier())
        .filter_map(|(corners, _)| *corners)
        .collect();
    if names.is_empty() {
        return paints;
    }
    paints
        .into_iter()
        .zip(boxes)
        .filter_map(|(paint, corners)| {
            let covers = paint.is_amplifier()
                && corners.is_some_and(|corners| names.iter().any(|name| overlaps(&corners, name)));
            if covers {
                without_text(&paint)
            } else {
                Some(paint)
            }
        })
        .collect()
}

const OVERLAP_TOLERANCE_PX: f64 = 1.0;

fn overlaps(a: &[P; 4], b: &[P; 4]) -> bool {
    for corners in [a, b] {
        for i in 0..corners.len() {
            let [x0, y0] = corners[i];
            let [x1, y1] = corners[(i + 1) % corners.len()];
            let len = hypot(x1 - x0, y1 - y0);
            if len == 0.0 {
                continue;
            }
            let (nx, ny) = (-(y1 - y0) / len, (x1 - x0) / len);
            let span = |points: &[P; 4]| {
                points
                    .iter()
                    .map(|[x, y]| x * nx + y * ny)
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
                        (low.min(at), high.max(at))
                    })
            };
            let (a, b) = (span(a), span(b));
            if a.1.min(b.1) - a.0.max(b.0) <= OVERLAP_TOLERANCE_PX {
                return false;
            }
        }
    }
    true
}

const TEXT_LINE_HEIGHT: f64 = 1.32;

fn text_box(paint: &Paint, context: &Context) -> Option<[P; 4]> {
    let text = paint.text.as_ref()?;
    let [ax, ay] = paint.geometry.as_point()?;
    if text.text.trim().is_empty() || text.line_placement || text.glyph {
        return None;
    }
    let scale = text.scale.unwrap_or(1.0);
    let lines: Vec<&str> = text.text.split('\n').collect();
    let width = widest_line(&lines, text.font, 1.0) * scale;
    let font_px = rendered_px(text);
    let height = font_px + (lines.len() as f64 - 1.0) * font_px * TEXT_LINE_HEIGHT;
    if !positive(width) || !positive(height) {
        return None;
    }
    let x0 = match text.align.unwrap_or(Align::Center) {
        Align::Left => 0.0,
        Align::Right => -width,
        Align::Center => -width / 2.0,
    };
    let y0 = match text.baseline.unwrap_or(Baseline::Middle) {
        Baseline::Top => 0.0,
        Baseline::Middle => -height / 2.0,
        Baseline::Bottom | Baseline::Alphabetic => -height,
    };
    let (sin, cos) = text.rotation.unwrap_or(0.0).sin_cos();
    let cx = ax / context.resolution + text.offset_x_px.unwrap_or(0.0);
    let cy = -ay / context.resolution + text.offset_y_px.unwrap_or(0.0);
    let corner = |x: f64, y: f64| [cx + x * cos - y * sin, cy + x * sin + y * cos];
    Some([
        corner(x0, y0),
        corner(x0 + width, y0),
        corner(x0 + width, y0 + height),
        corner(x0, y0 + height),
    ])
}

pub fn feature_latitude(feature: &Feature) -> f64 {
    if let Some(bounds) = feature.bounds {
        return latitude_from_mercator_y((bounds.min_y + bounds.max_y) / 2.0);
    }
    let mut first = None;
    feature.geometry.each(&mut |[_, y]| {
        first.get_or_insert(y);
    });
    first.map_or(0.0, latitude_from_mercator_y)
}

pub fn ground_pixels(meters: f64, feature: &Feature, context: &Context) -> f64 {
    projected_length(meters, feature_latitude(feature)) / context.resolution
}

pub fn format_full_label(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix} {name}").trim().to_owned()
    }
}

pub fn full_label(graphic: Name, custom: &str) -> String {
    format_full_label(graphic.label(), custom)
}

pub fn legible_designation(
    text: String,
    prefix: &str,
    scale: f64,
    font: Font,
    graphic_px: f64,
) -> (String, f64) {
    let trimmed = prefix.trim();
    if trimmed.is_empty() || font.px * scale >= MIN_LEGIBLE_TEXT_PX {
        return (text, scale);
    }
    let held = held_text_scale(scale, text_width(trimmed, font, 1.0), font.px, graphic_px);
    if held > 0.0 {
        (trimmed.to_owned(), held)
    } else {
        (String::new(), 0.0)
    }
}

pub fn line_color_of(feature: &Feature) -> Color {
    if feature.name.draws_as_obstacle() {
        Color::OBSTACLE
    } else {
        identity_color_of(feature)
    }
}

pub fn identity_color_of(feature: &Feature) -> Color {
    feature
        .props
        .identity
        .filter(|_| takes_identity_color(feature.name))
        .unwrap_or(Color::BLACK)
}

pub const LABEL_COLOR: Color = Color::BLACK;

pub fn halo() -> Halo {
    Halo {
        color: Color::WHITE,
        width_px: HALO_WIDTH,
    }
}

pub fn label_text(text: impl Into<std::borrow::Cow<'static, str>>, font: Font) -> Text {
    Text {
        halo: Some(halo()),
        ..Text::new(text, font, LABEL_COLOR)
    }
}

pub fn centered_label(
    at: P,
    text: impl Into<std::borrow::Cow<'static, str>>,
    font: Font,
    scale: f64,
    rotation: Option<f64>,
) -> Paint {
    Paint::text(
        at,
        Text {
            scale: Some(scale),
            rotation,
            align: Some(Align::Center),
            baseline: Some(Baseline::Middle),
            ..label_text(text, font)
        },
    )
}

pub fn axis_rotation(feature: &Feature) -> f64 {
    if let (Some(center), Some(anchor)) = (feature.graphic_center, feature.geometry.as_point())
        && center != anchor
    {
        return upright_rotation(anchor, center);
    }
    let theta = (feature.props.rotation.unwrap_or(0.0) * PI) / 180.0;
    upright_rotation([0.0, 0.0], [theta.cos(), theta.sin()])
}

pub fn scale_of(feature: &Feature, context: &Context) -> f64 {
    scale_of_font(feature, context, BASE_FONT_SIZE_PX)
}

pub fn scale_of_font(feature: &Feature, context: &Context, font_px: f64) -> f64 {
    cap_label_to_graphic(CONFIGURED_LABEL_SCALE, feature, context, font_px)
}

const PHASE_LINE_GAP_PX: f64 = 8.0;

fn enemy_prefixed(feature: &Feature, text: String) -> String {
    match (feature.props.hostile, text.is_empty()) {
        (false, _) => text,
        (true, true) => ENEMY.to_owned(),
        (true, false) => format!("{ENEMY} {text}"),
    }
}

fn enemy_outside(text: &str, left_of_end: bool) -> String {
    match text.strip_prefix(ENEMY).map(str::trim) {
        Some(rest) if !left_of_end && !rest.is_empty() => format!("{rest} {ENEMY}"),
        _ => text.to_owned(),
    }
}

pub fn phase_line_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = feature.geometry.as_line().filter(|line| line.len() >= 2) else {
        return Vec::new();
    };
    let (start, start_next) = (coords[0], coords[1]);
    let (end, end_prev) = (coords[coords.len() - 1], coords[coords.len() - 2]);
    let (text, scale) = legible_designation(
        enemy_prefixed(feature, full_label(name, feature.designation())),
        &enemy_prefixed(feature, name.label().to_owned()),
        scale_of(feature, context),
        FONT,
        path_length(coords) / context.resolution,
    );
    let line_work = Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature))
            .cap(Cap::Butt)
            .join(Join::Round),
    );
    if text.is_empty() {
        return vec![line_work];
    }
    let width = text_width(&text, FONT, scale);
    let gap_px = label_gap_px(PHASE_LINE_GAP_PX, scale);
    let end_label = |at: P, rotation: f64, align: Align, offset: f64| {
        let reach = if align == Align::Right { -width } else { 0.0 };
        let left_of_end = offset + reach < 0.0;
        Paint::text(
            at,
            Text {
                rotation: Some(rotation),
                align: Some(align),
                baseline: Some(Baseline::Middle),
                offset_x_px: Some(offset),
                scale: Some(scale),
                ..label_text(enemy_outside(&text, left_of_end), FONT)
            },
        )
    };
    vec![
        line_work,
        end_label(
            start,
            upright_rotation(start, start_next),
            Align::Left,
            if upright_flipped(start_next, start) {
                -gap_px - width
            } else {
                gap_px
            },
        ),
        end_label(
            end,
            upright_rotation(end_prev, end),
            Align::Right,
            if upright_flipped(end_prev, end) {
                -gap_px
            } else {
                gap_px + width
            },
        ),
    ]
}

const OBSTACLE_LABEL_GAP_PX: f64 = 8.0;

pub fn obstacle_line_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = feature.geometry.as_line().filter(|line| line.len() >= 2) else {
        return Vec::new();
    };
    let index = center_segment_index(coords);
    let (p1, p2) = (coords[index], coords[index + 1]);
    let length = segment_length(p1, p2);
    if length == 0.0 {
        return Vec::new();
    }
    let dir = [(p2[0] - p1[0]) / length, (p2[1] - p1[1]) / length];
    let mid = lerp(p1, p2, 0.5);
    let scale = scale_of(feature, context);
    let offset = ((BASE_FONT_SIZE_PX / 2.0) * scale + label_gap_px(OBSTACLE_LABEL_GAP_PX, scale))
        * context.resolution;
    let teeth = obstacle_tooth_size(coords, false, context.resolution);
    vec![
        centered_label(
            [mid[0] + dir[1] * offset, mid[1] - dir[0] * offset],
            full_label(name, feature.designation()),
            FONT,
            scale,
            Some(upright_rotation(p1, p2)),
        ),
        Paint::stroke(
            Geom::LineString(crenellated_path(
                coords,
                teeth.height_map,
                teeth.base_map,
                teeth.gap_map,
                1.0,
            )),
            line_stroke(line_color_of(feature)),
        ),
    ]
}

pub const ARC_LABEL_CLEARANCE_PX: f64 = 5.0;
const ARC_LABEL_MAX_HALF_GAP_RAD: f64 = (40.0 * PI) / 180.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LetterGap {
    Ring,
    Extent,
}

pub fn letter_gap_of(name: Name) -> Option<LetterGap> {
    match name {
        Name::AreaDefense
        | Name::Contain
        | Name::Control
        | Name::CordonAndKnock
        | Name::CordonAndSearch
        | Name::Deny
        | Name::Locate
        | Name::Isolate
        | Name::Occupy
        | Name::Retain
        | Name::Secure => Some(LetterGap::Ring),
        Name::Pursuit | Name::Turn | Name::TacticalTurn => Some(LetterGap::Extent),
        _ => None,
    }
}

pub fn mission_task_letter_font(ratio_locked: bool) -> Font {
    if ratio_locked {
        RATIO_LOCKED_LABEL_FONT
    } else {
        FONT
    }
}

pub fn symbol_letter_scale(feature: &Feature, context: &Context, font_px: f64) -> f64 {
    cap_label_to_graphic(MAX_GRAPHIC_LABEL_SCALE, feature, context, font_px)
}

pub fn mission_task_letter_desired_scale(
    feature: &Feature,
    context: &Context,
    ratio_locked: bool,
) -> f64 {
    if ratio_locked {
        cap_label_to_graphic(
            ratio_locked_label_scale(
                feature.graphic_size,
                feature.drawing_resolution,
                context.resolution,
            ),
            feature,
            context,
            RATIO_LOCKED_LABEL_FONT.px,
        )
    } else {
        symbol_letter_scale(feature, context, BASE_FONT_SIZE_PX)
    }
}

pub fn mission_task_graphic_px(feature: &Feature, context: &Context, gap: LetterGap) -> f64 {
    let diameter = feature
        .graphic_size
        .filter(|&size| size > 0.0)
        .map_or(0.0, |size| 2.0 * ground_pixels(size, feature, context));
    let extent = feature.bounds.map_or(0.0, |bounds| {
        bounds.width().max(bounds.height()) / context.resolution
    });
    let (first, second) = match gap {
        LetterGap::Ring => (diameter, extent),
        LetterGap::Extent => (extent, diameter),
    };
    let px = if first == 0.0 || first.is_nan() {
        second
    } else {
        first
    };
    if px > 0.0 { px } else { f64::INFINITY }
}

pub fn mission_task_letter_in_gap_scale(
    feature: &Feature,
    context: &Context,
    label: &str,
    ratio_locked: bool,
    gap: LetterGap,
) -> f64 {
    let font = mission_task_letter_font(ratio_locked);
    letter_in_gap_scale(
        mission_task_letter_desired_scale(feature, context, ratio_locked),
        text_width(label, font, 1.0),
        font.px,
        mission_task_graphic_px(feature, context, gap),
    )
}

pub fn mission_task_letter_scale(name: Name, feature: &Feature, context: &Context) -> f64 {
    let ratio_locked = is_ratio_locked_task(name);
    match letter_gap_of(name) {
        Some(gap) => {
            mission_task_letter_in_gap_scale(feature, context, name.label(), ratio_locked, gap)
        }
        None => mission_task_letter_desired_scale(feature, context, ratio_locked),
    }
}

pub fn mission_task_letter_clearance(clearance_px: f64, scale: f64) -> f64 {
    letter_gap_clearance(clearance_px, scale, CONFIGURED_LABEL_SCALE)
}

fn arc_letter_half_gap(
    label: &str,
    font: Font,
    scale: f64,
    axis: f64,
    radius: f64,
    context: &Context,
) -> f64 {
    let half_width = text_width(label, font, scale) / 2.0;
    let half_height = (font.px * scale * CAP_HEIGHT_FRACTION) / 2.0;
    let tangent = half_width * axis.sin().abs()
        + half_height * axis.cos().abs()
        + mission_task_letter_clearance(ARC_LABEL_CLEARANCE_PX, scale);
    ARC_LABEL_MAX_HALF_GAP_RAD.min((tangent * context.resolution) / radius)
}

pub fn arc_mission_task_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let label = name.label();
    let font = mission_task_letter_font(is_ratio_locked_task(name));
    let mut lines = feature.geometry.line_work();
    if lines.is_empty() {
        return Vec::new();
    }
    let scale = if label.is_empty() {
        0.0
    } else {
        mission_task_letter_scale(name, feature, context)
    };
    if let (Some(center), Some(point)) = (feature.graphic_center, feature.graphic_label_point) {
        let radius = segment_length(center, point);
        if radius > 0.0 && scale > 0.0 {
            let axis = (point[1] - center[1]).atan2(point[0] - center[0]);
            let half_gap = arc_letter_half_gap(label, font, scale, axis, radius, context);
            for line in lines.iter_mut().take(2) {
                *line = cut_arc_at_label(line, center, axis, half_gap);
            }
        }
    }
    let color = line_color_of(feature);
    let mut paints = Vec::new();
    lines.retain(|line| line.len() >= 2);
    if !lines.is_empty() {
        paints.push(Paint::stroke(
            Geom::MultiLineString(lines),
            line_stroke(color),
        ));
    }
    let rings = feature.geometry.filled_rings();
    if !rings.is_empty() {
        paints.push(Paint::fill_stroke(
            Geom::MultiPolygon(rings),
            Fill::new(color),
            line_stroke(color),
        ));
    }
    paints
}

const CONTAIN_ENY_ALONG: f64 = 0.45;

pub fn contain_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let label = Name::Contain.label();
    let font = mission_task_letter_font(true);
    let mut lines = feature.geometry.line_work();
    if lines.len() < 2 || lines[0].is_empty() || lines[1].is_empty() {
        return Vec::new();
    }
    let top = lines[0][0];
    let bottom = lines[1][lines[1].len() - 1];
    let center = [(top[0] + bottom[0]) / 2.0, (top[1] + bottom[1]) / 2.0];
    let radius = hypot(top[0] - center[0], top[1] - center[1]);
    let inner = lines
        .get(2 + (CONTAIN_TIC_COUNT - 1) / 2)
        .and_then(|tic| tic.last().copied());
    let Some(inner) = inner.filter(|_| radius > 0.0) else {
        return Vec::new();
    };
    let axis = (inner[1] - center[1]).atan2(inner[0] - center[0]);
    let ring = Feature {
        graphic_size: Some(ground_length(radius, latitude_from_mercator_y(center[1]))),
        bounds: Some(Bounds {
            min_x: center[0] - radius,
            min_y: center[1] - radius,
            max_x: center[0] + radius,
            max_y: center[1] + radius,
        }),
        ..feature.clone()
    };
    let scale = mission_task_letter_in_gap_scale(&ring, context, label, true, LetterGap::Ring);
    let mut texts = Vec::new();
    if scale > 0.0 {
        let half_gap = arc_letter_half_gap(label, font, scale, axis, radius, context);
        lines[0] = cut_arc_at_label(&lines[0], center, axis, half_gap);
        lines[1] = cut_arc_at_label(&lines[1], center, axis, half_gap);
        texts.push(centered_label(
            [
                center[0] + radius * axis.cos(),
                center[1] + radius * axis.sin(),
            ],
            label,
            font,
            scale,
            None,
        ));
    }
    let shaft = 2 + CONTAIN_TIC_COUNT;
    if let Some(line) = lines
        .get(shaft)
        .filter(|line| line.len() >= 2 && scale > 0.0)
    {
        let (tail, tip) = (line[0], line[line.len() - 1]);
        let length = segment_length(tail, tip);
        let clearance = mission_task_letter_clearance(ARC_LABEL_CLEARANCE_PX, scale);
        let width = text_width("ENY", font, 1.0);
        let eny_scale = scale.min((0.5 * (length / context.resolution) - 2.0 * clearance) / width);
        let half_gap = ((width * eny_scale) / 2.0 + clearance) * context.resolution;
        if length > 0.0 && font.px * eny_scale >= MIN_LEGIBLE_TEXT_PX {
            let gap = half_gap / length;
            lines[shaft] = vec![tail, lerp(tail, tip, CONTAIN_ENY_ALONG - gap)];
            lines.push(vec![lerp(tail, tip, CONTAIN_ENY_ALONG + gap), tip]);
            texts.push(centered_label(
                lerp(tail, tip, CONTAIN_ENY_ALONG),
                "ENY",
                font,
                eny_scale,
                Some(upright_rotation(tail, tip)),
            ));
        }
    }
    lines.retain(|line| line.len() >= 2);
    let mut paints = Vec::new();
    if !lines.is_empty() {
        paints.push(Paint::stroke(
            Geom::MultiLineString(lines),
            line_stroke(line_color_of(feature)),
        ));
    }
    paints.extend(texts);
    paints
}

pub fn mission_task_label_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let label = name.label();
    let Some(at) = feature.geometry.as_point().filter(|_| !label.is_empty()) else {
        return Vec::new();
    };
    let scale = mission_task_letter_scale(name, feature, context);
    if !positive(scale) {
        return Vec::new();
    }
    vec![centered_label(
        at,
        label,
        mission_task_letter_font(is_ratio_locked_task(name)),
        scale,
        Some(0.0),
    )]
}

const DEFAULT_LINE_LABEL_GAP_PX: f64 = 8.0;
const END_LABEL_SEPARATION_PX: f64 = 12.0;

pub fn end_labels_collide(start: P, end: P, widest_px: f64, resolution: f64) -> bool {
    2.0 * widest_px + END_LABEL_SEPARATION_PX > segment_length(start, end) / resolution
}

pub fn default_line_paint(
    name: Name,
    always_dashed: bool,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let Some(coords) = feature.geometry.as_line().filter(|line| line.len() >= 2) else {
        return Vec::new();
    };
    let literal_only = matches!(
        name,
        Name::IdentificationFriendOrFoeOff | Name::IdentificationFriendOrFoeOn
    );
    let named = if literal_only {
        ""
    } else {
        feature.designation().trim()
    };
    let identifier = enemy_prefixed(feature, full_label(name, named));
    let unlabelled = identifier.is_empty();
    let (start, after_start) = (coords[0], coords[1]);
    let (end, before_end) = (coords[coords.len() - 1], coords[coords.len() - 2]);
    let scale = scale_of(feature, context);
    let (text, text_scale) = legible_designation(
        identifier,
        &enemy_prefixed(feature, name.label().to_owned()),
        scale,
        FONT,
        path_length(coords) / context.resolution,
    );
    let gap = label_gap_px(DEFAULT_LINE_LABEL_GAP_PX, scale);
    let resolution = context.resolution;
    let mut stroke = line_stroke(line_color_of(feature));
    if always_dashed {
        stroke = stroke.dashed(&PLANNED_DASH_PX);
    }
    let line = Paint::stroke(feature.geometry.clone(), stroke);
    if text.is_empty() && !unlabelled {
        return vec![line];
    }
    let label = |at: P, text: String, rotation: f64, align: Align| {
        Paint::text(
            at,
            Text {
                rotation: Some(rotation),
                align: Some(align),
                baseline: Some(Baseline::Bottom),
                scale: Some(text_scale),
                ..label_text(text, FONT)
            },
        )
    };
    let widest_px = if text.is_empty() {
        0.0
    } else {
        text_width(&text, FONT, text_scale)
    };
    if end_labels_collide(start, end, widest_px, resolution) {
        let i = center_segment_index(coords);
        let (a, b) = (coords[i], coords[i + 1]);
        return vec![
            label(
                offset_above(lerp(a, b, 0.5), a, b, resolution, gap),
                text.clone(),
                upright_rotation(a, b),
                Align::Center,
            ),
            line,
        ];
    }
    let start_align = if upright_flipped(start, after_start) {
        Align::Right
    } else {
        Align::Left
    };
    let end_align = if upright_flipped(before_end, end) {
        Align::Left
    } else {
        Align::Right
    };
    vec![
        label(
            offset_above(start, start, after_start, resolution, gap),
            enemy_outside(&text, start_align == Align::Left),
            upright_rotation(start, after_start),
            start_align,
        ),
        label(
            offset_above(end, before_end, end, resolution, gap),
            enemy_outside(&text, end_align == Align::Left),
            upright_rotation(end, before_end),
            end_align,
        ),
        line,
    ]
}

fn flattened(geometry: &Geom) -> Geom {
    match geometry {
        Geom::Collection(_) => Geom::MultiLineString(geometry.line_work()),
        other => other.clone(),
    }
}

pub fn area_outline_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    vec![Paint::stroke(
        flattened(&feature.geometry),
        line_stroke(line_color_of(feature)),
    )]
}

pub fn area_fill_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    let color = line_color_of(feature);
    let stroke = line_stroke(color);
    match flattened(&feature.geometry) {
        Geom::MultiLineString(lines) => stroke_parts(feature.name, &lines, &stroke, 0),
        geometry @ (Geom::Polygon(_) | Geom::MultiPolygon(_)) => {
            vec![Paint::fill_stroke(geometry, Fill::new(color), stroke)]
        }
        geometry => vec![Paint::stroke(geometry, stroke)],
    }
}
