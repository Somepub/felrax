use crate::milgraphics::reference::core::anchors::{bow_from_anchors, polar, to_radians};
use crate::milgraphics::reference::core::drawn_anchors::{TURN_ARC_BEND, clamp_turn_bend};
use crate::milgraphics::reference::core::geometry::{
    create_arrow_head_polygon, get_curve_tangent_at_end,
};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_of;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::lerp;
use crate::milgraphics::reference::types::{CannotDraw, Drawn, Geom, Line, Options, P};
use std::f64::consts::SQRT_2;

const ARROWHEAD_RATIO: f64 = 0.3;
const CURVE_STEPS: usize = 32;
const LABEL_GAP_RATIO: f64 = 0.16;

struct Curve {
    points: Line,
    lengths: Vec<f64>,
    size: f64,
}

impl Curve {
    fn middle(&self) -> f64 {
        self.lengths[CURVE_STEPS] / 2.0
    }

    fn point_at(&self, target: f64) -> P {
        if target <= 0.0 {
            return self.points[0];
        }
        if target >= self.lengths[CURVE_STEPS] {
            return self.points[CURVE_STEPS];
        }
        let mut i = 1;
        while i < CURVE_STEPS && self.lengths[i] < target {
            i += 1;
        }
        let span = self.lengths[i] - self.lengths[i - 1];
        let t = if span > 0.0 {
            (target - self.lengths[i - 1]) / span
        } else {
            0.0
        };
        lerp(self.points[i - 1], self.points[i], t)
    }

    fn points_where(&self, keep: impl Fn(f64) -> bool) -> impl Iterator<Item = P> {
        self.points
            .iter()
            .zip(&self.lengths)
            .filter(move |&(_, &length)| keep(length))
            .map(|(&point, _)| point)
    }
}

fn curve(base: &Geom, opts: &Options) -> Drawn<Curve> {
    let frame = bow_from_anchors(line_of(base)?).ok_or(CannotDraw)?;
    let bend = clamp_turn_bend(frame.bend.or(opts.bend).unwrap_or(TURN_ARC_BEND));
    let side = if bend < 0.0 { -1.0 } else { 1.0 };
    let radius = frame.size * SQRT_2;
    let points: Line = (0..=CURVE_STEPS)
        .map(|i| {
            let phi = to_radians(side * (-135.0 + (90.0 * i as f64) / CURVE_STEPS as f64));
            polar(
                frame.center,
                frame.angle,
                radius * phi.cos(),
                side * frame.size + radius * phi.sin(),
            )
        })
        .collect();
    let mut lengths = vec![0.0];
    for (i, pair) in points.windows(2).enumerate() {
        lengths.push(lengths[i] + turf::distance(pair[0], pair[1]));
    }
    Ok(Curve {
        points,
        lengths,
        size: frame.size,
    })
}

fn half_gap(name: Name, size: f64, opts: &Options) -> f64 {
    let own = if name == Name::Turn {
        0.0
    } else {
        size * LABEL_GAP_RATIO
    };
    opts.label_gap.unwrap_or(own)
}

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    let curve = curve(base, opts)?;
    let direction = get_curve_tangent_at_end(&curve.points, 3)?;
    let head_size = opts.head_size.unwrap_or(curve.size * ARROWHEAD_RATIO);
    let head = create_arrow_head_polygon(curve.points[CURVE_STEPS], direction, head_size);
    let middle = curve.middle();
    let half_gap = half_gap(name, curve.size, opts).min(middle * 0.9);
    let (cut_before, cut_after) = (middle - half_gap, middle + half_gap);
    let mut before: Line = curve.points_where(|length| length < cut_before).collect();
    before.push(curve.point_at(cut_before));
    let mut after = vec![curve.point_at(cut_after)];
    after.extend(curve.points_where(|length| length > cut_after));
    Ok(Geom::Collection(vec![
        Geom::MultiLineString(vec![before, after]),
        Geom::Polygon(head),
    ]))
}

pub fn labels(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let curve = curve(base, opts)?;
    Ok(Geom::Point(curve.point_at(curve.middle())))
}
