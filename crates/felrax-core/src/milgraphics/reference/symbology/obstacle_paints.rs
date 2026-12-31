use crate::milgraphics::reference::name::Name::{self, *};
use crate::milgraphics::reference::symbology::decorations::{
    FORTIFIED_CRENEL_PX, FORTIFIED_HEIGHT_PX, FORTIFIED_MERLON_PX, FORTIFIED_MIN_PX,
    castellated_path, center_segment_index, centred_run, crenellated_path, decoration_scale,
    decoration_scale_with, lerp, obstacle_tooth_size, offset_below, parallel_path, path_length,
    split_at_corners, upright_rotation, walk_path,
};
use crate::milgraphics::reference::symbology::label_fit::label_gap_px;
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, full_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{FONT, line_stroke};
use crate::milgraphics::reference::types::{
    Baseline, Context, Feature, Fill, Geom, Line, P, Paint,
};
use std::f64::consts::PI;

fn drawn_path(feature: &Feature) -> Option<&Line> {
    match &feature.geometry {
        Geom::LineString(line) => Some(line),
        Geom::MultiLineString(lines) => lines.first(),
        _ => None,
    }
    .filter(|path| path.len() >= 2)
}

const RIGHT_OF_TRAVEL: f64 = -1.0;

pub fn anti_tank_wall_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = drawn_path(feature) else {
        return Vec::new();
    };
    let teeth = obstacle_tooth_size(path, false, context.resolution);
    vec![Paint::stroke(
        Geom::LineString(crenellated_path(
            path,
            teeth.height_map,
            teeth.base_map,
            teeth.gap_map,
            RIGHT_OF_TRAVEL,
        )),
        line_stroke(line_color_of(feature)),
    )]
}

const WIRE_MARK_PX: f64 = 14.0;
const UNDER: f64 = 0.5;
const CENTER: f64 = 0.0;
const OVER: f64 = -0.5;

struct WireStyle {
    oval: bool,
    always_railed: bool,
    per_group: usize,
    gap: f64,
    inner_gap: f64,
    rails: &'static [f64],
}

const FENCE: WireStyle = WireStyle {
    oval: false,
    always_railed: true,
    per_group: 1,
    gap: 1.5,
    inner_gap: 0.0,
    rails: &[CENTER],
};

const CONCERTINA: WireStyle = WireStyle {
    oval: true,
    ..FENCE
};

fn wire_style(name: Name) -> WireStyle {
    match name {
        WireUnspecified => WireStyle {
            always_railed: false,
            gap: 16.0 / WIRE_MARK_PX,
            ..FENCE
        },
        WireDoubleFence => WireStyle {
            per_group: 2,
            gap: 3.5,
            inner_gap: 5.0 / WIRE_MARK_PX,
            ..FENCE
        },
        WireDoubleApronFence => FENCE,
        WireLowWireFence => WireStyle {
            rails: &[UNDER],
            ..FENCE
        },
        WireHighWireFence => WireStyle {
            rails: &[UNDER, OVER],
            ..FENCE
        },
        WireSingleConcertina => WireStyle {
            rails: &[UNDER],
            ..CONCERTINA
        },
        WireDoubleStrandConcertina => WireStyle {
            rails: &[UNDER, CENTER],
            ..CONCERTINA
        },
        WireTripleStrandConcertina => WireStyle {
            rails: &[UNDER, OVER],
            ..CONCERTINA
        },
        _ => WireStyle { gap: 6.0, ..FENCE },
    }
}

fn wire_mark(point: P, [tx, ty]: P, size: f64, oval: bool) -> Vec<Line> {
    let half = size / 2.0;
    let corner = |u: f64, v: f64| [point[0] + tx * u - ty * v, point[1] + ty * u + tx * v];
    if !oval {
        return vec![
            vec![corner(-half, half), corner(half, -half)],
            vec![corner(-half, -half), corner(half, half)],
        ];
    }
    let ring = (0..=360)
        .step_by(20)
        .map(|degrees| {
            let t = (f64::from(degrees) * PI) / 180.0;
            corner((t.cos() * size) / 2.0, (t.sin() * size) / 2.0)
        })
        .collect();
    vec![ring]
}

pub fn wire_obstacle_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = drawn_path(feature) else {
        return Vec::new();
    };
    let style = wire_style(name);
    let stroke = line_stroke(line_color_of(feature));
    let scale = decoration_scale(path, false, context.resolution, WIRE_MARK_PX);
    let size = WIRE_MARK_PX * scale * context.resolution;
    let mut paints = Vec::new();
    if style.always_railed || size <= 0.0 {
        paints.extend(style.rails.iter().map(|offset| {
            Paint::stroke(
                Geom::LineString(parallel_path(path, offset * size)),
                stroke.clone(),
            )
        }));
    }
    if size <= 0.0 {
        return paints;
    }
    let inner_gap = style.inner_gap * size;
    let step = size + inner_gap;
    let group_length = style.per_group as f64 * size + (style.per_group as f64 - 1.0) * inner_gap;
    let mut marks = Vec::new();
    for run in split_at_corners(path) {
        for from in centred_run(path_length(&run), group_length, style.gap * size) {
            for i in 0..style.per_group {
                if let Some(at) = walk_path(&run, from + size / 2.0 + i as f64 * step) {
                    marks.extend(wire_mark(at.point, at.dir, size, style.oval));
                }
            }
        }
    }
    if !marks.is_empty() {
        paints.push(Paint::stroke(Geom::MultiLineString(marks), stroke));
    }
    paints
}

const ANTI_TANK_TOOTH_PX: f64 = 30.0;
const MINE_GAP: f64 = 0.8;
const MINE_RADIUS: f64 = 0.3;
const MINE_DEPTH: f64 = 0.4;
const MAX_TEETH: f64 = 200_000.0;

fn mine_disc(center: P, radius: f64) -> Line {
    (0..=360)
        .step_by(20)
        .map(|degrees| {
            let t = (f64::from(degrees) * PI) / 180.0;
            [center[0] + t.cos() * radius, center[1] + t.sin() * radius]
        })
        .collect()
}

pub fn anti_tank_ditch_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = drawn_path(feature) else {
        return Vec::new();
    };
    let filled = name != AntiTankDitchUnderConstruction;
    let mines = name == AntiTankDitchReinforcedWithMines;
    let side = if mines { -1.0 } else { 1.0 };
    let height_ratio = 3f64.sqrt() / 2.0;
    let color = line_color_of(feature);
    let stroke = line_stroke(color);
    let mut paints = vec![Paint::stroke(
        Geom::LineString(path.clone()),
        stroke.clone(),
    )];
    let scale = decoration_scale(
        path,
        false,
        context.resolution,
        ANTI_TANK_TOOTH_PX * height_ratio,
    );
    let width = ANTI_TANK_TOOTH_PX * scale * context.resolution;
    if width <= 0.0 {
        return paints;
    }
    let total = path_length(path);
    let pitch = width * if mines { 1.0 + MINE_GAP } else { 1.0 };
    let teeth = (total / pitch).floor();
    if !(1.0..=MAX_TEETH).contains(&teeth) {
        return paints;
    }
    let lead = (total - teeth * pitch) / 2.0;
    let at = |along: f64, off: f64| {
        walk_path(path, along.max(0.0).min(total)).map(|spot| {
            [
                spot.point[0] - spot.dir[1] * off * side,
                spot.point[1] + spot.dir[0] * off * side,
            ]
        })
    };
    for i in 0..teeth as usize {
        let start = lead + i as f64 * pitch;
        let (Some(a), Some(b), Some(apex)) = (
            at(start, 0.0),
            at(start + width, 0.0),
            at(start + width / 2.0, width * height_ratio),
        ) else {
            continue;
        };
        let ring = vec![a, b, apex, a];
        paints.push(if filled {
            Paint::fill(Geom::Polygon(vec![ring]), Fill::new(color))
        } else {
            Paint::stroke(Geom::LineString(ring), stroke.clone())
        });
        if !mines {
            continue;
        }
        if let Some(center) = at(start + width + (width * MINE_GAP) / 2.0, width * MINE_DEPTH) {
            paints.push(Paint::fill(
                Geom::Polygon(vec![mine_disc(center, width * MINE_RADIUS)]),
                Fill::new(color),
            ));
        }
    }
    paints
}

const FORTIFIED_LABEL_GAP_PX: f64 = 8.0;

pub fn fortified_line_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(path) = drawn_path(feature) else {
        return Vec::new();
    };
    let scale = decoration_scale_with(
        path,
        false,
        context.resolution,
        FORTIFIED_HEIGHT_PX,
        FORTIFIED_MERLON_PX,
        FORTIFIED_MIN_PX,
    );
    let mut paints = vec![Paint::stroke(
        Geom::LineString(castellated_path(
            path,
            FORTIFIED_MERLON_PX * scale * context.resolution,
            FORTIFIED_CRENEL_PX * scale * context.resolution,
            FORTIFIED_HEIGHT_PX * scale * context.resolution,
            None,
        )),
        line_stroke(line_color_of(feature)),
    )];
    let text = full_label(feature.name, feature.designation());
    if text.trim().is_empty() {
        return paints;
    }
    let index = center_segment_index(path);
    let (a, b) = (path[index], path[index + 1]);
    let label_scale = scale_of(feature, context);
    let at = offset_below(
        lerp(a, b, 0.5),
        a,
        b,
        context.resolution,
        label_gap_px(FORTIFIED_LABEL_GAP_PX, label_scale),
    );
    let mut paint = centered_label(
        at,
        text.trim().to_owned(),
        FONT,
        label_scale,
        Some(upright_rotation(a, b)),
    );
    if let Some(text) = &mut paint.text {
        text.baseline = Some(Baseline::Top);
    }
    paints.push(paint);
    paints
}
