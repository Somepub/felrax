use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::dash_fit::PLANNED_DASH_PX;
use crate::milgraphics::reference::symbology::decorations::{
    cut_gap_along_path, lerp, offset_above, path_length, projected_mid_segment, text_width,
    upright_flipped, upright_rotation,
};
use crate::milgraphics::reference::symbology::label_fit::{
    label_gap_px, letter_gap_clearance, letter_in_gap_scale,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    full_label, label_text, legible_designation, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{
    BASE_FONT_SIZE_PX, CONFIGURED_LABEL_SCALE, ENEMY, FONT, line_stroke,
};
use crate::milgraphics::reference::types::{
    Align, Baseline, Context, Feature, Geom, Line, P, Paint, Text, TextKind,
};

const LABEL_OFFSET_PX: f64 = 8.0;
const FLIGHT_PATH_LABEL: &str = "MFP";
const FLIGHT_PATH_GAP_PADDING_PX: f64 = 4.0;

fn vertices(feature: &Feature) -> Option<&Line> {
    feature
        .geometry
        .as_line()
        .filter(|coords| coords.len() >= 2)
}

fn text_mark(
    at: P,
    text: String,
    scale: f64,
    [from, to]: [P; 2],
    align: Align,
    baseline: Baseline,
) -> Paint {
    Paint::text(
        at,
        Text {
            kind: Some(TextKind::Doctrinal),
            rotation: Some(upright_rotation(from, to)),
            align: Some(align),
            baseline: Some(baseline),
            scale: Some(scale),
            ..label_text(text, FONT)
        },
    )
}

fn mark_above(
    at: P,
    text: &str,
    scale: f64,
    [from, to]: [P; 2],
    align: Align,
    context: &Context,
) -> Paint {
    let gap_px = label_gap_px(LABEL_OFFSET_PX, scale);
    text_mark(
        offset_above(at, from, to, context.resolution, gap_px),
        text.to_owned(),
        scale,
        [from, to],
        align,
        Baseline::Bottom,
    )
}

pub fn hostile_end_marks(
    feature: &Feature,
    coords: &[P],
    scale: f64,
    context: &Context,
) -> Vec<Paint> {
    if !feature.props.hostile {
        return Vec::new();
    }
    let (text, scale) = legible_designation(
        ENEMY.to_owned(),
        ENEMY,
        scale,
        FONT,
        path_length(coords) / context.resolution,
    );
    if text.is_empty() {
        return Vec::new();
    }
    let (start, after_start) = (coords[0], coords[1]);
    let (end, before_end) = (coords[coords.len() - 1], coords[coords.len() - 2]);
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
        mark_above(
            start,
            &text,
            scale,
            [start, after_start],
            start_align,
            context,
        ),
        mark_above(end, &text, scale, [before_end, end], end_align, context),
    ]
}

pub fn coordinated_fire_line_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = vertices(feature) else {
        return Vec::new();
    };
    let (index, t) = projected_mid_segment(coords);
    let segment = [coords[index], coords[index + 1]];
    let own_scale = scale_of(feature, context);
    let mut paints = hostile_end_marks(feature, coords, own_scale, context);
    let (text, scale) = legible_designation(
        full_label(name, feature.designation().trim()),
        name.label(),
        own_scale,
        FONT,
        path_length(coords) / context.resolution,
    );
    if !text.is_empty() {
        let middle = lerp(segment[0], segment[1], t);
        paints.push(mark_above(
            middle,
            &text,
            scale,
            segment,
            Align::Center,
            context,
        ));
    }
    paints.push(Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature)).dashed(&PLANNED_DASH_PX),
    ));
    paints
}

pub fn engineer_work_line_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = vertices(feature) else {
        return Vec::new();
    };
    let designation = feature.designation().trim();
    let scale = scale_of(feature, context);
    let (ends, ends_scale) = legible_designation(
        full_label(name, ""),
        name.label(),
        scale,
        FONT,
        path_length(coords) / context.resolution,
    );
    let mut paints = Vec::new();
    if !ends.is_empty() {
        let first = [coords[0], coords[1]];
        let last = [coords[coords.len() - 2], coords[coords.len() - 1]];
        let (start_align, end_align) = (
            if upright_flipped(first[0], first[1]) {
                Align::Right
            } else {
                Align::Left
            },
            if upright_flipped(last[0], last[1]) {
                Align::Left
            } else {
                Align::Right
            },
        );
        paints.push(mark_above(
            first[0],
            &ends,
            ends_scale,
            first,
            start_align,
            context,
        ));
        paints.push(mark_above(
            last[1], &ends, ends_scale, last, end_align, context,
        ));
    }
    if !designation.is_empty() {
        paints.extend(
            coords
                .windows(2)
                .filter(|pair| pair[0] != pair[1])
                .map(|pair| {
                    mark_above(
                        lerp(pair[0], pair[1], 0.5),
                        designation,
                        scale,
                        [pair[0], pair[1]],
                        Align::Center,
                        context,
                    )
                }),
        );
    }
    paints.push(Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature)),
    ));
    paints
}

pub fn munition_flight_path_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = vertices(feature) else {
        return Vec::new();
    };
    let (index, t) = projected_mid_segment(coords);
    let segment = [coords[index], coords[index + 1]];
    if segment[0] == segment[1] {
        return Vec::new();
    }
    let scale = letter_in_gap_scale(
        scale_of(feature, context),
        text_width(FLIGHT_PATH_LABEL, FONT, 1.0),
        BASE_FONT_SIZE_PX,
        path_length(coords) / context.resolution,
    );
    let half_gap_px = if scale == 0.0 {
        0.0
    } else {
        text_width(FLIGHT_PATH_LABEL, FONT, scale) / 2.0
            + letter_gap_clearance(FLIGHT_PATH_GAP_PADDING_PX, scale, CONFIGURED_LABEL_SCALE)
    };
    let cut = cut_gap_along_path(coords, index, t, half_gap_px * context.resolution);
    let mut paints = Vec::new();
    if scale != 0.0 {
        paints.push(text_mark(
            cut.center,
            FLIGHT_PATH_LABEL.to_owned(),
            scale,
            segment,
            Align::Center,
            Baseline::Middle,
        ));
    }
    paints.push(Paint::stroke(
        Geom::MultiLineString(cut.outline),
        line_stroke(line_color_of(feature)),
    ));
    paints
}
