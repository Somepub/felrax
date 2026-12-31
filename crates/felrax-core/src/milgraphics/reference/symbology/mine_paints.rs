use crate::milgraphics::reference::core::js::truthy_or;
use crate::milgraphics::reference::symbology::dash_fit::PLANNED_DASH_PX;
use crate::milgraphics::reference::symbology::decorations::{
    DECORATION_MIN_PX, centred_run, decoration_scale_with, extent, path_length, segment_length,
    split_at_corners,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{ENEMY, FONT, line_stroke};
use crate::milgraphics::reference::symbology::symbol_fit::fit_symbol_scale;
use crate::milgraphics::reference::types::{Context, Feature, Geom, Line, P, Paint};
use std::f64::consts::{PI, SQRT_2};

const DISC_RADIUS: f64 = 26000.0;
const SLOTS: usize = 3;
const MINE_GLYPH_GAP_PX: f64 = 10.0;
const INSET: f64 = 0.55;

fn disc(at: P, radius: f64) -> Line {
    (0..=360)
        .step_by(15)
        .map(|degrees| {
            let t = (f64::from(degrees) * PI) / 180.0;
            [at[0] + t.cos() * radius, at[1] + t.sin() * radius]
        })
        .collect()
}

fn outline(feature: &Feature) -> Paint {
    Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature)),
    )
}

fn middle_of(ring: &[P]) -> P {
    let (min, max) = extent(ring);
    [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0]
}

fn enemy_marks(feature: &Feature, context: &Context, ring: &[P], bearings: [f64; 2]) -> Vec<Paint> {
    if !feature.props.hostile {
        return Vec::new();
    }
    let middle = middle_of(ring);
    let scale = scale_of(feature, context);
    bearings
        .into_iter()
        .filter_map(|bearing| ring_crossing(ring, middle, bearing))
        .map(|at| centered_label(at, ENEMY, FONT, scale, None))
        .collect()
}

pub fn minefield_area_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(rings) = feature.geometry.as_polygon() else {
        return Vec::new();
    };
    let mut paints = vec![outline(feature)];
    if let Some(ring) = rings.first().filter(|ring| ring.len() >= 4) {
        paints.extend(enemy_marks(
            feature,
            context,
            ring,
            MINEFIELD_ENEMY_BEARINGS,
        ));
    }
    paints
}

fn hostile_peak(feature: &Feature, ring: &[P]) -> Option<Paint> {
    let (min, max) = extent(ring);
    let half_width = (max[0] - min[0]) / 2.0;
    if !feature.props.hostile || half_width.is_nan() || half_width <= 0.0 {
        return None;
    }
    let apex = [
        (min[0] + max[0]) / 2.0,
        max[1] + half_width * 2.0 * HOSTILE_PEAK_HEIGHT,
    ];
    Some(Paint::stroke(
        Geom::MultiLineString(vec![
            vec![[min[0], max[1]], apex],
            vec![apex, [max[0], max[1]]],
        ]),
        line_stroke(line_color_of(feature)).dashed(&PLANNED_DASH_PX),
    ))
}

pub fn mine_fill_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(center) = feature.geometry.as_point() else {
        return Vec::new();
    };
    let gap = MINE_GLYPH_GAP_PX * context.resolution;
    let outer_slots = (SLOTS - 1) as f64 / 2.0;
    let half_width = (2.0 * DISC_RADIUS + gap) * outer_slots + DISC_RADIUS;
    let scale = fit_symbol_scale(feature, center, half_width, DISC_RADIUS, &[]) * INSET;
    let radius = DISC_RADIUS * scale;
    let pitch = 2.0 * radius + gap * scale;
    (0..SLOTS)
        .map(|i| {
            let x = center[0] + (i as f64 - outer_slots) * pitch;
            Paint::stroke(
                Geom::LineString(disc([x, center[1]], radius)),
                line_stroke(line_color_of(feature)),
            )
        })
        .collect()
}

const FENCE_MARK_PX: f64 = 9.0;
const FENCE_PITCH_PX: f64 = 26.0;
const FENCE_ENEMY_BEARINGS: [f64; 2] = [60.0, 300.0];
const MINEFIELD_ENEMY_BEARINGS: [f64; 2] = [90.0, 270.0];
const HOSTILE_PEAK_HEIGHT: f64 = 0.6;
const FENCE_LETTER_BEARINGS: [f64; 4] = [0.0, 90.0, 180.0, 270.0];

fn ring_crossing(ring: &[P], from: P, bearing: f64) -> Option<P> {
    let (dx, dy) = ((bearing * PI) / 180.0).sin_cos();
    let mut best: Option<f64> = None;
    for pair in ring.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let denom = dx * ey - dy * ex;
        if denom.abs() < 1e-9 {
            continue;
        }
        let s = ((a[0] - from[0]) * ey - (a[1] - from[1]) * ex) / denom;
        let u = ((a[0] - from[0]) * dy - (a[1] - from[1]) * dx) / denom;
        if s <= 0.0 || !(0.0..=1.0).contains(&u) {
            continue;
        }
        if best.is_none_or(|best| s > best) {
            best = Some(s);
        }
    }
    best.map(|best| [from[0] + dx * best, from[1] + dy * best])
}

struct Fence {
    pitch: f64,
    size: f64,
    letters: Vec<P>,
}

fn mined_outline(feature: &Feature, context: &Context) -> (Vec<Paint>, Option<Fence>) {
    let Some(ring) = feature
        .geometry
        .as_polygon()
        .and_then(|rings| rings.first())
        .filter(|ring| ring.len() >= 4)
    else {
        return (Vec::new(), None);
    };
    let mut paints = vec![outline(feature)];
    paints.extend(hostile_peak(feature, ring));
    let fence_scale = truthy_or(
        Some(decoration_scale_with(
            ring,
            true,
            context.resolution,
            FENCE_MARK_PX,
            FENCE_PITCH_PX,
            DECORATION_MIN_PX,
        )),
        DECORATION_MIN_PX / FENCE_MARK_PX,
    );
    let pitch = FENCE_PITCH_PX * fence_scale * context.resolution;
    if path_length(ring) <= pitch * 4.0 {
        return (paints, None);
    }
    let middle = middle_of(ring);
    let mut letters: Vec<P> = FENCE_LETTER_BEARINGS
        .into_iter()
        .filter_map(|bearing| ring_crossing(ring, middle, bearing))
        .collect();
    let scale = scale_of(feature, context);
    for &at in &letters {
        let mut paint = centered_label(at, "M", FONT, scale, None);
        if let Some(text) = &mut paint.text {
            text.fill = line_color_of(feature);
        }
        paints.push(paint);
    }
    for paint in enemy_marks(feature, context, ring, FENCE_ENEMY_BEARINGS) {
        letters.extend(paint.geometry.as_point());
        paints.push(paint);
    }
    let fence = Fence {
        pitch,
        size: FENCE_MARK_PX * fence_scale * context.resolution,
        letters,
    };
    (paints, Some(fence))
}

pub fn mined_area_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    mined_outline(feature, context).0
}

fn crosses_along(run: &[P], fence: &Fence) -> Vec<Line> {
    if run.len() < 2 {
        return Vec::new();
    }
    let mut along = vec![0.0];
    for pair in run.windows(2) {
        along.push(along[along.len() - 1] + segment_length(pair[0], pair[1]));
    }
    let arm = fence.size / SQRT_2;
    let cross_span = fence.size * SQRT_2;
    let mut crosses = Vec::new();
    let mut seg = 1;
    for from in centred_run(
        along[along.len() - 1],
        cross_span,
        (fence.pitch - cross_span).max(0.0),
    ) {
        let d = from + cross_span / 2.0;
        while seg < along.len() - 1 && along[seg] < d {
            seg += 1;
        }
        let (a, b) = (run[seg - 1], run[seg]);
        let span = along[seg] - along[seg - 1];
        let (t, [ux, uy]) = if span > 0.0 {
            (
                (d - along[seg - 1]) / span,
                [(b[0] - a[0]) / span, (b[1] - a[1]) / span],
            )
        } else {
            (0.0, [1.0, 0.0])
        };
        let at = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let clear = fence
            .letters
            .iter()
            .all(|&letter| segment_length(at, letter) > fence.pitch * 0.9);
        if !clear {
            continue;
        }
        crosses.extend([1.0, -1.0].map(|sign| {
            let dx = (ux - sign * uy) * arm;
            let dy = (uy + sign * ux) * arm;
            vec![[at[0] - dx, at[1] - dy], [at[0] + dx, at[1] + dy]]
        }));
    }
    crosses
}

pub fn mined_area_fenced_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let (mut paints, fence) = mined_outline(feature, context);
    let Some((fence, ring)) = fence.zip(
        feature
            .geometry
            .as_polygon()
            .and_then(|rings| rings.first()),
    ) else {
        return paints;
    };
    let crosses: Vec<Line> = split_at_corners(ring)
        .iter()
        .flat_map(|run| crosses_along(run, &fence))
        .collect();
    if !crosses.is_empty() {
        paints.push(Paint::stroke(
            Geom::MultiLineString(crosses),
            line_stroke(line_color_of(feature)),
        ));
    }
    paints
}
