use crate::milgraphics::reference::core::anchors::{
    across, parallel_rail_anchors, rectangle_from_axis,
};
use crate::milgraphics::reference::core::axis_width::with_width_point;
use crate::milgraphics::reference::core::drawn_base::normalize_drawn_base;
use crate::milgraphics::reference::core::families::is_rectangular;
use crate::milgraphics::reference::core::mercator::{
    ground_length, lon_lat_to_mercator, mercator_to_lon_lat,
};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::name::{BaseKind, Name};
use crate::milgraphics::reference::types::{Line, P};
use crate::milgraphics::{Cp, GraphicSidc, entries};

#[cfg(test)]
mod tests;

const AXIS_HALF_WIDTH_PX: f64 = 20.0;
pub(super) const RECTANGLE_HALF_WIDTH_PX: f64 = 55.0;
const RAIL_GAP_PX: f64 = 50.0;
const S_CURVE_OFFSET_PX: (f64, f64) = (30.0, 100.0);

impl GraphicSidc {
    pub fn control_points(self, clicks: &[Cp], resolution: f64) -> Vec<Cp> {
        let name = self.entry_index().and_then(entries::reference_name);
        let Some(name) = name.filter(|_| resolution.is_finite() && resolution > 0.0) else {
            return clicks.to_vec();
        };
        if name.base_kind() != BaseKind::Line || clicks.len() < 2 {
            return clicks.to_vec();
        }
        let clicked: Line = clicks
            .iter()
            .map(|point| mercator_to_lon_lat([point.x, -point.y]))
            .collect();
        points_from_clicks(name, &clicked, resolution)
            .into_iter()
            .map(lon_lat_to_mercator)
            .map(|[x, y]| Cp::new(x, -y))
            .collect()
    }
}

pub(super) fn points_from_clicks(name: Name, clicks: &[P], resolution: f64) -> Line {
    let &[first, second, ..] = clicks else {
        return clicks.to_vec();
    };
    let screen_meters = |px: f64| ground_length(px * resolution, first[1]);
    if is_rectangular(name) {
        let half_width = clicks
            .get(2)
            .map(|&click| across(second, click, turf::bearing(first, second)).abs())
            .filter(|&half| half > 0.0)
            .unwrap_or_else(|| screen_meters(RECTANGLE_HALF_WIDTH_PX));
        let mut corners = rectangle_from_axis(first, second, half_width);
        corners.pop();
        return corners;
    }
    let stored = match name {
        Name::Escort => normalize_drawn_base(name, &[turf::midpoint(first, second), first, second]),
        Name::Contain if clicks.len() == 2 => {
            vec![first, second, turf::midpoint(first, second)]
        }
        Name::Infiltration | Name::Exfiltrate if clicks.len() >= 3 => {
            readable_s_curve(clicks, resolution)
        }
        Name::Bridge | Name::Gap | Name::AssaultCrossing | Name::FordEasy | Name::FordDifficult
            if clicks.len() == 2 =>
        {
            let stored = match name {
                Name::FordEasy | Name::FordDifficult => 3,
                _ => 4,
            };
            parallel_rail_anchors(clicks, stored, Some(RAIL_GAP_PX * resolution))
                .unwrap_or_else(|| clicks.to_vec())
        }
        _ => normalize_drawn_base(
            name,
            &with_width_point(name, clicks, screen_meters(AXIS_HALF_WIDTH_PX)),
        ),
    };
    with_readable_first_segment(name, stored, resolution)
}

fn shortest_first_segment_px(name: Name) -> Option<f64> {
    match name {
        Name::AviationDirectionOfAttack => Some(80.0),
        Name::Fix | Name::TacticalFix => Some(145.0),
        _ => None,
    }
}

pub(super) fn with_readable_first_segment(name: Name, points: Line, resolution: f64) -> Line {
    let Some(px) = shortest_first_segment_px(name) else {
        return points;
    };
    let projected: Line = points.iter().copied().map(lon_lat_to_mercator).collect();
    let (dx, dy) = (
        projected[1][0] - projected[0][0],
        projected[1][1] - projected[0][1],
    );
    let (length, shortest) = (dx.hypot(dy), px * resolution);
    if length == 0.0 || length >= shortest {
        return points;
    }
    let stretch = shortest / length - 1.0;
    let moved = projected[1..]
        .iter()
        .map(|&[x, y]| mercator_to_lon_lat([x + dx * stretch, y + dy * stretch]));
    std::iter::once(points[0]).chain(moved).collect()
}

fn readable_s_curve(clicks: &[P], resolution: f64) -> Line {
    let mut out = clicks.to_vec();
    let [a, c, b] = [clicks[0], clicks[1], clicks[2]].map(lon_lat_to_mercator);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let chord = dx.hypot(dy);
    if chord == 0.0 {
        return out;
    }
    let (ux, uy) = (dx / chord, dy / chord);
    let offset = (c[1] - a[1]) * ux - (c[0] - a[0]) * uy;
    let along = (c[0] - a[0]) * ux + (c[1] - a[1]) * uy;
    let (least, most) = S_CURVE_OFFSET_PX;
    let side = if offset < 0.0 { -1.0 } else { 1.0 };
    let held = offset.abs().clamp(least * resolution, most * resolution) * side;
    if held != offset {
        out[1] =
            mercator_to_lon_lat([a[0] + ux * along - uy * held, a[1] + uy * along + ux * held]);
    }
    out
}
