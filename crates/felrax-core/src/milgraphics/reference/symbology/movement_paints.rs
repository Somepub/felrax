use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::curved_text::{
    PathAlign, distance_along_path, text_along_path,
};
use crate::milgraphics::reference::symbology::dash_fit::stroke_parts;
use crate::milgraphics::reference::symbology::decorations::{
    align_along, lerp, path_length, segment_length, text_width, upright_rotation,
};
use crate::milgraphics::reference::symbology::label_fit::{
    label_gap_px, letter_gap_clearance, letter_in_gap_scale,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::routed_task_paints::graphic_extent_px;
use crate::milgraphics::reference::symbology::style::{
    BASE_FONT_SIZE_PX, CONFIGURED_LABEL_SCALE, ENEMY, FONT, MAX_GRAPHIC_LABEL_SCALE, line_stroke,
};
use crate::milgraphics::reference::types::{Align, Context, Feature, Fill, Geom, Line, P, Paint};
use std::f64::consts::{FRAC_PI_2, PI};

const ENEMY_GAP_PX: f64 = 12.0;
const SPAN_SHARE: f64 = 0.7;

fn anchors(feature: &Feature) -> &[P] {
    match &feature.geometry {
        Geom::MultiPoint(points) | Geom::LineString(points) => points,
        _ => &[],
    }
}

fn span_proportional_scale(a: P, b: P, resolution: f64) -> f64 {
    let span_px = segment_length(a, b) / resolution;
    MAX_GRAPHIC_LABEL_SCALE.min((span_px * SPAN_SHARE) / BASE_FONT_SIZE_PX)
}

fn aligned_label(at: P, value: &str, scale: f64, rotation: f64, align: Align) -> Paint {
    let mut paint = centered_label(at, value.to_owned(), FONT, scale, Some(rotation));
    if let Some(text) = &mut paint.text {
        text.align = Some(align);
    }
    paint
}

struct Along {
    at: P,
    from: P,
    to: P,
}

fn point_along(path: &[P], s: f64) -> Along {
    let mut walked = 0.0;
    for (i, pair) in path.windows(2).enumerate() {
        let (from, to) = (pair[0], pair[1]);
        let length = segment_length(from, to);
        if walked + length >= s || i + 2 == path.len() {
            let t = if length == 0.0 {
                0.0
            } else {
                ((s - walked) / length).clamp(0.0, 1.0)
            };
            return Along {
                at: lerp(from, to, t),
                from,
                to,
            };
        }
        walked += length;
    }
    let end = |point: Option<&P>| point.copied().unwrap_or([f64::NAN; 2]);
    Along {
        at: end(path.first()),
        from: end(path.first()),
        to: end(path.last()),
    }
}

fn on_arrow(context: &Context, path: &[P], straight: Paint, align: PathAlign) -> Vec<Paint> {
    let (Some(text), Some(anchor)) = (&straight.text, straight.geometry.as_point()) else {
        return vec![straight];
    };
    if path.len() < 2 || text.text.is_empty() {
        return vec![straight];
    }
    let natural = distance_along_path(path, anchor);
    let half_px = text_width(&text.text, text.font, text.scale.unwrap_or(1.0)) / 2.0;
    let to_middle = context.resolution
        * match align {
            PathAlign::End => -half_px,
            PathAlign::Center => 0.0,
        };
    let at = natural + to_middle - to_middle;
    if let Some(bent) = text_along_path(path, at, align, text, context) {
        return bent;
    }
    if at == natural {
        vec![straight]
    } else {
        vec![Paint {
            geometry: Geom::Point(point_along(path, at).at),
            ..straight
        }]
    }
}

pub fn movement_graphic_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    feature.geometry.as_lines().map_or_else(Vec::new, |lines| {
        stroke_parts(feature.name, lines, &line_stroke(line_color_of(feature)), 0)
    })
}

const APPROACH_GAP_PX: f64 = 10.0;
const APPROACH_LABEL_POSITION: f64 = 0.25;

fn approach_letter_scale(feature: &Feature, context: &Context, letter: &str) -> f64 {
    letter_in_gap_scale(
        scale_of(feature, context),
        text_width(letter, FONT, 1.0),
        BASE_FONT_SIZE_PX,
        graphic_extent_px(feature, context),
    )
}

pub fn envelopment_graphic_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some((run, rest)) = feature
        .geometry
        .as_lines()
        .and_then(|lines| lines.split_first())
        .filter(|(_, rest)| !rest.is_empty())
    else {
        return Vec::new();
    };
    let &[start, end, ..] = run.as_slice() else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let as_line = |line: Line| Paint::stroke(Geom::LineString(line), stroke.clone());
    let length = segment_length(start, end);
    let scale = approach_letter_scale(feature, context, Name::Envelopment.label());
    let mut paints = Vec::new();
    if length != 0.0 && scale == 0.0 {
        paints.push(as_line(run.clone()));
    } else if length != 0.0 {
        let [cx, cy] = lerp(start, end, APPROACH_LABEL_POSITION);
        let gap = letter_gap_clearance(APPROACH_GAP_PX, scale, CONFIGURED_LABEL_SCALE)
            * context.resolution;
        let ux = (end[0] - start[0]) / length;
        let uy = (end[1] - start[1]) / length;
        let mut after = vec![[cx + ux * gap, cy + uy * gap]];
        after.extend_from_slice(&run[1..]);
        paints.push(as_line(vec![start, [cx - ux * gap, cy - uy * gap]]));
        paints.push(as_line(after));
    }
    paints.extend(rest.iter().cloned().map(as_line));
    paints
}

pub fn envelopment_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let &[start, end, ..] = anchors(feature) else {
        return Vec::new();
    };
    let letter = Name::Envelopment.label();
    let scale = approach_letter_scale(feature, context, letter);
    if scale == 0.0 {
        return Vec::new();
    }
    vec![centered_label(
        lerp(start, end, APPROACH_LABEL_POSITION),
        letter,
        FONT,
        scale,
        Some(-(end[1] - start[1]).atan2(end[0] - start[0])),
    )]
}

const TRIANGLE_RING_LENGTH: usize = 4;

pub fn mobile_defense_graphic_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    let color = line_color_of(feature);
    let stroke = line_stroke(color);
    feature.geometry.as_lines().map_or_else(Vec::new, |lines| {
        lines
            .iter()
            .map(|line| {
                if line.len() == TRIANGLE_RING_LENGTH && line.first() == line.last() {
                    Paint::fill_stroke(
                        Geom::Polygon(vec![line.clone()]),
                        Fill::new(color),
                        stroke.clone(),
                    )
                } else {
                    Paint::stroke(Geom::LineString(line.clone()), stroke.clone())
                }
            })
            .collect()
    })
}

pub fn mobile_defense_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    anchors(feature).first().map_or_else(Vec::new, |&at| {
        vec![centered_label(
            at,
            "MD",
            FONT,
            scale_of(feature, context),
            Some(0.0),
        )]
    })
}

const HEAD_LETTER_AT: f64 = 0.35;
const HEAD_LETTER_SIZE: f64 = 0.65;
const HEAD_LETTER_CAP: f64 = 1.5;

fn letter_with_name(letter: &'static str, feature: &Feature, context: &Context) -> Vec<Paint> {
    let &[base, tip, ref path @ ..] = anchors(feature) else {
        return Vec::new();
    };
    let head_px = segment_length(base, tip) / context.resolution;
    let scale = ((head_px * HEAD_LETTER_SIZE) / BASE_FONT_SIZE_PX)
        .min(MAX_GRAPHIC_LABEL_SCALE * HEAD_LETTER_CAP);
    let rear = [2.0 * base[0] - tip[0], 2.0 * base[1] - tip[1]];
    let mut paints = vec![centered_label(
        lerp(base, tip, HEAD_LETTER_AT),
        letter,
        FONT,
        scale,
        Some(upright_rotation(base, tip)),
    )];
    paints.extend(behind_arrowhead(
        context,
        [rear, base],
        path,
        feature.designation(),
    ));
    paints
}

pub fn turning_movement_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    letter_with_name("T", feature, context)
}

pub fn frontal_attack_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    letter_with_name("A", feature, context)
}

const ARROWHEAD_LABEL_CLEARANCE_PX: f64 = 10.0;

fn behind_arrowhead(context: &Context, [c0, c1]: [P; 2], path: &[P], value: &str) -> Vec<Paint> {
    let span = segment_length(c0, c1);
    if span == 0.0 || value.is_empty() {
        return Vec::new();
    }
    let scale = span_proportional_scale(c0, c1, context.resolution);
    let clearance = label_gap_px(ARROWHEAD_LABEL_CLEARANCE_PX, scale) * context.resolution;
    let at = [
        c1[0] - ((c1[0] - c0[0]) / span) * clearance,
        c1[1] - ((c1[1] - c0[1]) / span) * clearance,
    ];
    let straight = aligned_label(
        at,
        value,
        scale,
        upright_rotation(c0, c1),
        align_along(Align::Right, c0, c1),
    );
    on_arrow(context, path, straight, PathAlign::End)
}

pub fn avenue_of_approach_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let &[c0, c1, left, right, ref path @ ..] = anchors(feature) else {
        return Vec::new();
    };
    let value = format!("AA {}", feature.designation().trim());
    let mut paints = behind_arrowhead(context, [c0, c1], path, value.trim_end());
    if feature.props.hostile {
        let middle = [(left[0] + right[0]) / 2.0, (left[1] + right[1]) / 2.0];
        let scale = span_proportional_scale(c0, c1, context.resolution);
        let gap = label_gap_px(ENEMY_GAP_PX, scale) * context.resolution;
        paints.extend([left, right].map(|rail| {
            let (dx, dy) = (rail[0] - middle[0], rail[1] - middle[1]);
            let length = segment_length(middle, rail);
            let at = if length == 0.0 {
                rail
            } else {
                [rail[0] + (dx / length) * gap, rail[1] + (dy / length) * gap]
            };
            centered_label(at, ENEMY, FONT, scale, None)
        }));
    }
    paints
}

pub fn counterattack_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let &[c0, c1, ref path @ ..] = anchors(feature) else {
        return Vec::new();
    };
    let value = format!("CATK {}", feature.designation().trim());
    behind_arrowhead(context, [c0, c1], path, value.trim_end())
}

fn axis_name(
    feature: &Feature,
    context: &Context,
    span: [P; 2],
    published: &[P],
    behind_head: f64,
) -> Vec<Paint> {
    let name = feature.designation().trim();
    let path = if published.len() >= 2 {
        published
    } else {
        &span
    };
    let total = path_length(path);
    if total == 0.0 {
        return Vec::new();
    }
    let scale = span_proportional_scale(span[0], span[1], context.resolution);
    let mut paints = Vec::new();
    if !name.is_empty() {
        let room = total
            - label_gap_px(ARROWHEAD_LABEL_CLEARANCE_PX, scale) * context.resolution
            - behind_head;
        let Along { at, from, to } = point_along(path, room.max(0.0) / 2.0);
        let straight = centered_label(
            at,
            name.to_owned(),
            FONT,
            scale,
            Some(upright_rotation(from, to)),
        );
        paints = on_arrow(context, published, straight, PathAlign::Center);
    }
    let rear = [path[0], path[1]];
    let length = segment_length(rear[0], rear[1]);
    if feature.props.hostile && length > 0.0 {
        let [r0, r1] = rear;
        let (ux, uy) = ((r1[0] - r0[0]) / length, (r1[1] - r0[1]) / length);
        let half_width = segment_length(span[0], span[1]);
        let out = half_width + label_gap_px(ENEMY_GAP_PX, scale) * context.resolution;
        let along = (length / 2.0).min(half_width);
        let at = [r0[0] + ux * along, r0[1] + uy * along];
        let rotation = Some(upright_rotation(r0, r1));
        paints.extend([1.0, -1.0].map(|side| {
            let beside = [at[0] - uy * out * side, at[1] + ux * out * side];
            centered_label(beside, ENEMY, FONT, scale, rotation)
        }));
    }
    paints
}

fn twist_behind_head(crossing: P, path: &[P]) -> f64 {
    if path.len() < 2 {
        return 0.0;
    }
    (2.0 * (path_length(path) - distance_along_path(path, crossing))).max(0.0)
}

pub fn aviation_axis_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let &[c0, c1, crossing, ref path @ ..] = anchors(feature) else {
        return Vec::new();
    };
    if path.is_empty() {
        return Vec::new();
    }
    let behind_head = twist_behind_head(crossing, path);
    axis_name(feature, context, [c0, c1], path, behind_head)
}

pub fn attack_helicopter_axis_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let &[c0, c1, crossing, before, ref path @ ..] = anchors(feature) else {
        return Vec::new();
    };
    let behind_head = twist_behind_head(crossing, path);
    let mut paints = axis_name(feature, context, [c0, c1], path, behind_head);
    let color = line_color_of(feature);
    let stroke = line_stroke(color);
    let heading = (crossing[1] - before[1]).atan2(crossing[0] - before[0]);
    let half = segment_length(c0, c1) * 0.5;
    let off = |from: P, angle: f64, distance: f64| {
        [
            from[0] + angle.cos() * distance,
            from[1] + angle.sin() * distance,
        ]
    };
    let mut up = heading + FRAC_PI_2;
    if up.sin() < 0.0 {
        up += PI;
    }
    let top = off(crossing, up, half);
    let bottom = off(crossing, up + PI, half);
    let foot = half * 0.3;
    let head = half * 0.2;
    let tip = off(crossing, up, half + half * 0.4);
    let as_line = |line: Line| Paint::stroke(Geom::LineString(line), stroke.clone());
    paints.push(as_line(vec![bottom, top]));
    paints.push(as_line(vec![
        off(bottom, heading, foot),
        off(bottom, heading, -foot),
    ]));
    paints.push(Paint::fill_stroke(
        Geom::Polygon(vec![vec![
            tip,
            off(top, heading, head),
            off(top, heading, -head),
            tip,
        ]]),
        Fill::new(color),
        stroke.clone(),
    ));
    paints
}

pub fn axis_of_advance_label_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let &[c0, c1, ref path @ ..] = anchors(feature) else {
        return Vec::new();
    };
    if segment_length(c0, c1) == 0.0 {
        return Vec::new();
    }
    if name != Name::InfiltrationLane {
        return axis_name(feature, context, [c0, c1], path, 0.0);
    }
    if feature.designation().is_empty() {
        return Vec::new();
    }
    let straight = centered_label(
        lerp(c0, c1, 0.5),
        feature.designation().to_owned(),
        FONT,
        span_proportional_scale(c0, c1, context.resolution),
        Some(upright_rotation(c0, c1)),
    );
    on_arrow(context, path, straight, PathAlign::Center)
}

pub fn movement_label_paint(_feature: &Feature, _context: &Context) -> Vec<Paint> {
    Vec::new()
}

pub fn advance_to_contact_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let &[c0, c1, ref path @ ..] = anchors(feature) else {
        return Vec::new();
    };
    axis_name(feature, context, [c0, c1], path, 0.0)
}

pub fn bridge_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let &[c0, c1, ..] = anchors(feature) else {
        return Vec::new();
    };
    vec![centered_label(
        c0,
        feature.designation().to_owned(),
        FONT,
        scale_of(feature, context),
        Some(upright_rotation(c0, c1)),
    )]
}
