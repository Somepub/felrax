use crate::milgraphics::reference::symbology::decorations::{
    DECORATION_MIN_PX, HeadMeasure, LINE_OF_CONTACT_OFFSET_PX, WAVE_AMPLITUDE_PX,
    WAVE_WAVELENGTH_PX, decoration_scale, path_length, path_point_at, screen_sized_arrow_head,
    segment_length, up_sign, upright_rotation, wave_path,
};
use crate::milgraphics::reference::symbology::label_fit::label_gap_px;
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{
    BASE_FONT_SIZE_PX, ENEMY, FONT, MAX_GRAPHIC_LABEL_SCALE, RATIO_LOCKED_LABEL_FONT, line_stroke,
};
use crate::milgraphics::reference::types::{Align, Color, Context, Feature, Fill, Geom, P, Paint};

const END_LABEL_PAD_PX: f64 = 10.0;
const HOSTILE: Color = Color::rgb(255, 0, 0);
const FRIEND: Color = Color::rgb(0, 0, 255);
const HEADED_LINE_LABEL_SHARE: f64 = 0.1;

fn end_text_paints(feature: &Feature, context: &Context, coords: &[P], text: &str) -> Vec<Paint> {
    if text.is_empty() {
        return Vec::new();
    }
    let (start, end) = (coords[0], coords[coords.len() - 1]);
    let scale = scale_of(feature, context);
    let gap = label_gap_px(END_LABEL_PAD_PX, scale);
    let reversed = end[0] < start[0];
    [(start, end, reversed), (end, start, !reversed)]
        .map(|(at, other, leads_right)| {
            let (align, offset) = if leads_right {
                (Align::Left, gap)
            } else {
                (Align::Right, -gap)
            };
            let rotation = Some(upright_rotation(at, other));
            let mut paint = centered_label(at, text.to_owned(), FONT, scale, rotation);
            if let Some(text) = &mut paint.text {
                text.align = Some(align);
                text.offset_x_px = Some(offset);
            }
            paint
        })
        .to_vec()
}

pub fn forward_line_of_own_troops_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = feature.geometry.as_line().filter(|line| line.len() >= 2) else {
        return Vec::new();
    };
    let resolution = context.resolution;
    let scale = decoration_scale(coords, false, resolution, WAVE_AMPLITUDE_PX);
    let wave = wave_path(
        coords,
        WAVE_WAVELENGTH_PX * scale * resolution,
        WAVE_AMPLITUDE_PX * scale * resolution,
        1.0,
        0.0,
    );
    let mut paints = vec![Paint::stroke(
        Geom::LineString(wave),
        line_stroke(line_color_of(feature)),
    )];
    paints.extend(end_text_paints(
        feature,
        context,
        coords,
        &if feature.props.hostile {
            format!("{ENEMY}\n{}", feature.name.label())
        } else {
            feature.name.label().to_owned()
        },
    ));
    paints
}

pub fn line_of_contact_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = feature.geometry.as_line().filter(|line| line.len() >= 2) else {
        return Vec::new();
    };
    let resolution = context.resolution;
    let scale = decoration_scale(coords, false, resolution, WAVE_AMPLITUDE_PX);
    let offset_scale = scale.max(DECORATION_MIN_PX / WAVE_AMPLITUDE_PX);
    let enemy_side = up_sign(path_point_at(coords, path_length(coords) / 2.0).dir);
    let wave = |color: Color, side: f64| {
        Paint::stroke(
            Geom::LineString(wave_path(
                coords,
                WAVE_WAVELENGTH_PX * scale * resolution,
                -(WAVE_AMPLITUDE_PX * scale * resolution),
                side,
                LINE_OF_CONTACT_OFFSET_PX * offset_scale * resolution,
            )),
            line_stroke(color),
        )
    };
    let mut paints = vec![wave(HOSTILE, enemy_side), wave(FRIEND, -enemy_side)];
    paints.extend(end_text_paints(feature, context, coords, "LC"));
    paints
}

pub fn arrowheaded_line_paint(
    label: &str,
    open_head: bool,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let color = line_color_of(feature);
    let stroke = line_stroke(color);
    let members = feature.geometry.members();
    let path = members
        .iter()
        .find_map(Geom::as_line)
        .map_or(&[][..], Vec::as_slice);
    let mut paints: Vec<Paint> = members
        .iter()
        .filter_map(|member| {
            let Geom::Polygon(rings) = member else {
                return Some(Paint::stroke(member.clone(), stroke.clone()));
            };
            let head = screen_sized_arrow_head(
                rings.first()?,
                path,
                context.arrowhead_resolution,
                HeadMeasure::Reach,
            )?;
            match head.as_slice() {
                &[tip, left, right, ..] if open_head => Some(Paint::stroke(
                    Geom::LineString(vec![left, tip, right]),
                    stroke.clone(),
                )),
                _ => Some(Paint::fill_stroke(
                    Geom::Polygon(vec![head]),
                    Fill::new(color),
                    stroke.clone(),
                )),
            }
        })
        .collect();
    let (Some(&start), Some(&next), Some(&end)) = (path.first(), path.get(1), path.last()) else {
        return paints;
    };
    let length = segment_length(start, end);
    if label.is_empty() || length == 0.0 {
        return paints;
    }
    let scale = MAX_GRAPHIC_LABEL_SCALE
        .min((HEADED_LINE_LABEL_SHARE * (length / context.resolution)) / BASE_FONT_SIZE_PX);
    paints.push(centered_label(
        [(start[0] + next[0]) / 2.0, (start[1] + next[1]) / 2.0],
        label.to_owned(),
        RATIO_LOCKED_LABEL_FONT,
        scale,
        Some(upright_rotation(start, end)),
    ));
    paints
}
