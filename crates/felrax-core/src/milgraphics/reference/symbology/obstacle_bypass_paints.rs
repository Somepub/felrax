use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::{
    end_mark_scale, lerp, segment_length, solid_arrow_head,
};
use crate::milgraphics::reference::symbology::paint_functions::line_color_of;
use crate::milgraphics::reference::symbology::style::line_stroke;
use crate::milgraphics::reference::types::{Context, Feature, Fill, Geom, Line, P, Paint};

const ARROWHEAD_PX: f64 = 26.0;
const ARROWHEAD_HALF_ANGLE_DEG: f64 = 20.0;
const ZIGZAG_COUNT: usize = 5;
const ZIGZAG_AMPLITUDE: f64 = 0.11;
const BROKEN_STUB_SHARE: f64 = 0.41;
const BROKEN_TICK_SHARE: f64 = 0.14;

fn rear_bar(name: Name, a: P, b: P) -> Vec<Line> {
    let length = segment_length(a, b);
    if length == 0.0 {
        return vec![vec![a, b]];
    }
    let normal = [-(b[1] - a[1]) / length, (b[0] - a[0]) / length];
    let beside = |on: P, offset: f64| [on[0] + normal[0] * offset, on[1] + normal[1] * offset];
    match name {
        Name::ObstacleBypassDifficult => {
            let swing = length * ZIGZAG_AMPLITUDE;
            let mut path = vec![a];
            path.extend((1..ZIGZAG_COUNT * 2).map(|i| {
                let on = lerp(a, b, i as f64 / (ZIGZAG_COUNT * 2) as f64);
                beside(on, if i % 2 == 1 { swing } else { -swing })
            }));
            path.push(b);
            vec![path]
        }
        Name::ObstacleBypassImpossible => {
            let half_tick = (length * BROKEN_TICK_SHARE) / 2.0;
            [(a, BROKEN_STUB_SHARE), (b, 1.0 - BROKEN_STUB_SHARE)]
                .into_iter()
                .flat_map(|(end, t)| {
                    let on = lerp(a, b, t);
                    [
                        vec![end, on],
                        vec![beside(on, -half_tick), beside(on, half_tick)],
                    ]
                })
                .collect()
        }
        _ => vec![vec![a, b]],
    }
}

pub fn obstacle_bypass_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(parts) = feature.geometry.as_lines() else {
        return Vec::new();
    };
    let color = line_color_of(feature);
    let stroke = line_stroke(color);
    let [upper, lower, bar, ..] = parts.as_slice() else {
        return vec![Paint::stroke(feature.geometry.clone(), stroke)];
    };
    let (&[bar_start, .., bar_end], true) = (bar.as_slice(), upper.len() >= 2 && lower.len() >= 2)
    else {
        return Vec::new();
    };
    let mut paints = vec![
        Paint::stroke(
            Geom::MultiLineString(vec![upper.clone(), lower.clone()]),
            stroke.clone(),
        ),
        Paint::stroke(
            Geom::MultiLineString(rear_bar(name, bar_start, bar_end)),
            stroke,
        ),
    ];
    let scale = end_mark_scale(upper, context.arrowhead_resolution, ARROWHEAD_PX);
    if scale <= 0.0 {
        return paints;
    }
    let size = ARROWHEAD_PX * scale * context.arrowhead_resolution;
    paints.extend(
        [upper, lower]
            .into_iter()
            .filter_map(|line| {
                solid_arrow_head(
                    line[0],
                    line[line.len() - 1],
                    size,
                    ARROWHEAD_HALF_ANGLE_DEG,
                )
            })
            .map(|head| Paint::fill(Geom::Polygon(vec![head]), Fill::new(color))),
    );
    paints
}
