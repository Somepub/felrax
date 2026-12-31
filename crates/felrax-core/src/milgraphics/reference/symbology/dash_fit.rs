use crate::milgraphics::reference::core::families::{dashed_parts_of, filled_parts_of};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Cap, Context, Fill, Geom, Line, Paint, Stroke};

pub const PLANNED_DASH_PX: [f64; 2] = [12.0, 8.0];
const DASH_CAP_PX: f64 = 12.0;
const DASH_FULL_SIZE_PX: f64 = 160.0;
const DASH_SCALE_STEPS: [f64; 4] = [1.0, 0.75, 0.5, 0.25];
const MIN_SEGMENT_PX: f64 = 1.0;

pub fn dash_scale(shape_px: f64) -> f64 {
    let raw = shape_px / DASH_FULL_SIZE_PX;
    DASH_SCALE_STEPS
        .into_iter()
        .find(|&step| raw >= step)
        .unwrap_or(0.25)
}

pub fn fit_dash(dash_px: &[f64], scale: f64) -> Vec<f64> {
    let longest = dash_px.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let cap = if longest > DASH_CAP_PX {
        DASH_CAP_PX / longest
    } else {
        1.0
    };
    dash_px
        .iter()
        .map(|segment| (segment * cap * scale).max(MIN_SEGMENT_PX))
        .collect()
}

fn stroked_extent_px(paints: &[Paint], resolution: f64) -> f64 {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for paint in paints {
        if paint.stroke.is_none() && paint.fill.is_none() {
            continue;
        }
        paint.geometry.each(&mut |point| {
            for axis in 0..2 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        });
    }
    if max[0] >= min[0] && resolution > 0.0 {
        (max[0] - min[0]).max(max[1] - min[1]) / resolution
    } else {
        0.0
    }
}

pub fn with_fitted_dashes(mut paints: Vec<Paint>, context: &Context) -> Vec<Paint> {
    let dashed = |paint: &Paint| {
        paint
            .stroke
            .as_ref()
            .and_then(|stroke| stroke.dash_px.as_ref())
            .is_some_and(|dash| !dash.is_empty())
    };
    if !paints.iter().any(dashed) {
        return paints;
    }
    let scale = dash_scale(stroked_extent_px(&paints, context.resolution));
    for paint in paints.iter_mut().filter(|paint| dashed(paint)) {
        if let Some(stroke) = &mut paint.stroke {
            let factor = if stroke.dash_sized { 1.0 } else { scale };
            stroke.dash_px = stroke.dash_px.as_ref().map(|dash| fit_dash(dash, factor));
            stroke.cap = Some(stroke.cap.unwrap_or(Cap::Butt));
        }
    }
    paints
}

pub fn stroke_parts(name: Name, parts: &[Line], stroke: &Stroke, first_index: usize) -> Vec<Paint> {
    let dashed = dashed_parts_of(name);
    let filled = filled_parts_of(name);
    let (mut solid, mut broken, mut rings) = (Vec::new(), Vec::new(), Vec::new());
    for (i, part) in parts.iter().enumerate() {
        let index = i + first_index;
        if filled.contains(&index) && part.len() >= 3 {
            rings.push(closed_ring(part));
        } else if dashed.contains(&index) {
            broken.push(part.clone());
        } else {
            solid.push(part.clone());
        }
    }
    let mut out = Vec::new();
    if !solid.is_empty() {
        out.push(Paint::stroke(Geom::MultiLineString(solid), stroke.clone()));
    }
    if !broken.is_empty() {
        out.push(Paint::stroke(
            Geom::MultiLineString(broken),
            stroke.clone().dashed(&PLANNED_DASH_PX),
        ));
    }
    for ring in rings {
        out.push(Paint::fill_stroke(
            Geom::Polygon(vec![ring]),
            Fill::new(stroke.color),
            stroke.clone(),
        ));
    }
    out
}

pub fn closed_ring(part: &[[f64; 2]]) -> Line {
    let mut ring = part.to_vec();
    if ring.first() != ring.last() {
        ring.push(part[0]);
    }
    ring
}
