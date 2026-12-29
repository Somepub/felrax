use crate::milgraphics::reference::core::js::{hypot, round};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::{
    cut_gap_along_path, projected_mid_segment, run_vector, split_at_corners, text_width,
};
use crate::milgraphics::reference::symbology::echelon_paints::EchelonRun;
use crate::milgraphics::reference::symbology::mid_label_line_paints::hostile_end_marks;
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{BASE_FONT_SIZE_PX, FONT, line_stroke};
use crate::milgraphics::reference::types::{Color, Context, Echelon, Feature, Geom, P, Paint};
use std::f64::consts::PI;

const BOUNDARY_GAP_PX: f64 = 10.0;

fn across_px(echelon: Option<Echelon>) -> f64 {
    match echelon {
        None => 0.0,
        Some(Echelon::TeamCrew) => 7.0,
        Some(Echelon::Squad | Echelon::Section | Echelon::Platoon) => 5.0,
        Some(_) => 10.0,
    }
}

pub fn boundary_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = feature.geometry.as_line().filter(|line| line.len() >= 2) else {
        return Vec::new();
    };
    let (index, t) = projected_mid_segment(coords);
    let [dx, dy] = run_vector(coords, index, t, false);
    let length = hypot(dx, dy);
    if length == 0.0 {
        return Vec::new();
    }
    let scale = scale_of(feature, context);
    let glyph = EchelonRun {
        along: [dx, dy],
        echelon: feature.props.echelon,
        color: Color::BLACK,
        scale,
        resolution: context.resolution,
    };
    let glyph_half_px = glyph.width_px() / 2.0;
    let half_gap = if glyph_half_px > 0.0 {
        (glyph_half_px + BOUNDARY_GAP_PX * scale) * context.resolution
    } else {
        0.0
    };
    let cut = cut_gap_along_path(coords, index, t, half_gap);
    let mid = cut.center;
    let mut paints = hostile_end_marks(feature, coords, scale, context);
    let designation = feature.designation().trim();
    if !designation.is_empty() {
        let mut rotation = -dy.atan2(dx);
        let mut side = 1.0;
        if !(-PI / 2.0..=PI / 2.0).contains(&rotation) {
            rotation += PI;
            side = -1.0;
        }
        if rotation > PI {
            rotation -= 2.0 * PI;
        }
        let offset = (BASE_FONT_SIZE_PX / 2.0 + across_px(feature.props.echelon) + BOUNDARY_GAP_PX)
            * scale
            * context.resolution;
        paints.push(centered_label(
            [
                mid[0] + side * (-dy / length) * offset,
                mid[1] + side * (dx / length) * offset,
            ],
            designation.to_owned(),
            FONT,
            scale,
            Some(rotation),
        ));
    }
    paints.extend(glyph.marks(mid));
    let mut outline = if half_gap > 0.0 {
        cut.outline
    } else {
        split_at_corners(coords)
    };
    outline.retain(|run| run.len() > 1);
    paints.push(Paint::stroke(
        Geom::MultiLineString(outline),
        line_stroke(line_color_of(feature)),
    ));
    paints
}

const AZIMUTH_LABEL_GAP_PX: f64 = 16.0;
const BAND_LABEL_FIT_SHARE: f64 = 0.85;
const LABEL_LINE_PX: f64 = BASE_FONT_SIZE_PX * 1.2;
const RANGE_BLOCK_CLEARANCE_PX: f64 = 8.0;
const RANGE_BLOCK_LIFT_PX: f64 = LABEL_LINE_PX / 2.0 + RANGE_BLOCK_CLEARANCE_PX;

fn format_range(meters: f64) -> String {
    if !meters.is_finite() {
        return "0".to_owned();
    }
    let digits = format!("{:.0}", round(meters));
    let mut grouped = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn format_azimuth(degrees: f64) -> String {
    format!("{:03}", (round(degrees) % 360.0 + 360.0) % 360.0)
}

fn fit_to_px(text: &str, room_px: f64, scale: f64) -> f64 {
    scale.min((room_px * BAND_LABEL_FIT_SHARE) / text_width(text, FONT, 1.0))
}

fn offset_label(at: P, text: String, scale: f64, [x, y]: P) -> Paint {
    let mut paint = centered_label(at, text, FONT, scale, None);
    if let Some(text) = &mut paint.text {
        text.offset_x_px = Some(x);
        text.offset_y_px = Some(y);
    }
    paint
}

fn circular_range_label(center: P, middle: P, range: f64, scale: f64, context: &Context) -> Paint {
    let radius = 2.0 * hypot(middle[0] - center[0], middle[1] - center[1]);
    let text = format!("MIN RG {}", format_range(range));
    let fitted = fit_to_px(&text, (2.0 * radius) / context.resolution, scale);
    offset_label(
        [center[0], center[1] - radius],
        text,
        fitted,
        [0.0, RANGE_BLOCK_LIFT_PX * fitted],
    )
}

fn sector_apex_label(apex: P, middle: P, scale: f64) -> Option<Paint> {
    let (dx, dy) = (middle[0] - apex[0], middle[1] - apex[1]);
    let length = hypot(dx, dy);
    let gap = AZIMUTH_LABEL_GAP_PX * scale;
    (length > 0.0).then(|| {
        offset_label(
            apex,
            format_azimuth((dx.atan2(dy) * 180.0) / PI),
            scale,
            [(-dx / length) * gap, (dy / length) * gap],
        )
    })
}

fn sector_range_label(apex: P, middle: P, range: f64, scale: f64, context: &Context) -> Paint {
    let text = format!("RG {}", format_range(range));
    let spacing = hypot(middle[0] - apex[0], middle[1] - apex[1]) * 2.0;
    let fitted = fit_to_px(&text, spacing / context.resolution, scale);
    offset_label(middle, text, fitted, [0.0, -RANGE_BLOCK_LIFT_PX * fitted])
}

fn sector_edge_label(apex: P, at: P, azimuth: f64, scale: f64, context: &Context) -> Paint {
    let text = format_azimuth(azimuth);
    let (dx, dy) = (at[0] - apex[0], at[1] - apex[1]);
    let length = hypot(dx, dy);
    let fitted = fit_to_px(&text, length / context.resolution, scale);
    let gap = AZIMUTH_LABEL_GAP_PX * fitted;
    let offset = if length == 0.0 {
        [0.0, 0.0]
    } else {
        [(dx / length) * gap, (-dy / length) * gap]
    };
    offset_label(at, text, fitted, offset)
}

pub fn range_fan_label_paint(_name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some([center, middle, edges @ ..]) = feature.geometry.as_points().map(Vec::as_slice) else {
        return Vec::new();
    };
    let Some(band) = feature.range_fan_bands.first() else {
        return Vec::new();
    };
    let scale = scale_of(feature, context);
    if !feature.range_fan_sector {
        return vec![circular_range_label(
            *center, *middle, band.range, scale, context,
        )];
    }
    let mut paints = Vec::new();
    paints.extend(sector_apex_label(*center, *middle, scale));
    paints.push(sector_range_label(
        *center, *middle, band.range, scale, context,
    ));
    for (at, azimuth) in edges.iter().zip([band.left_azimuth, band.right_azimuth]) {
        if let Some(azimuth) = azimuth {
            paints.push(sector_edge_label(*center, *at, azimuth, scale, context));
        }
    }
    paints
}
