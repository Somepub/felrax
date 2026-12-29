use crate::milgraphics::reference::symbology::label_fit::lifted_anchor;
use crate::milgraphics::reference::symbology::paint_functions::{halo, line_color_of};
use crate::milgraphics::reference::symbology::style::{FONT, line_stroke};
use crate::milgraphics::reference::symbology::symbol_fit::{fit_symbol_scale, sample_segments};
use crate::milgraphics::reference::types::{
    Align, Baseline, Cap, Color, Context, Feature, Fill, Geom, Hatch, Join, Line, P, Paint,
    Painter, Stroke, Text,
};
use std::f64::consts::PI;

const HAZARD_YELLOW: Color = Color::rgb(0xFF, 0xEB, 0x00);
const HALF_WIDTH: f64 = 200_000.0;
const HALF_HEIGHT: f64 = 170_000.0;
const TRIANGLE: [P; 4] = [
    [-HALF_WIDTH, HALF_HEIGHT],
    [HALF_WIDTH, HALF_HEIGHT],
    [0.0, -HALF_HEIGHT],
    [-HALF_WIDTH, HALF_HEIGHT],
];
const EDGES: [[P; 2]; 3] = [
    [TRIANGLE[0], TRIANGLE[1]],
    [TRIANGLE[1], TRIANGLE[2]],
    [TRIANGLE[2], TRIANGLE[3]],
];
const LABEL_CLEARANCE_PX: f64 = 10.0;
const LABEL_BLOCK_PX: f64 = 20.0;
const INSET: f64 = 0.62;
const MARK_HALF_WIDTH: f64 = 80_000.0;
const CROSS_Y: f64 = 55_000.0;
const LETTER_Y: f64 = 120_000.0;
const LETTER_DIVISOR: f64 = 44.0;
const TOXIC_LETTER_Y: f64 = -95_000.0;
const TOXIC_LETTER_DIVISOR: f64 = 60.0;
const BOWL_AT: P = [-0.747, 0.054];
const BOWL_RADIUS: f64 = 0.253;
const BOWL_STEPS: usize = 28;
const STEM_WIDTH: f64 = 0.0661;
const ARM: [P; 7] = [
    [-0.747, 0.28],
    [-0.459, 0.28],
    [-0.183, 0.156],
    [0.0, 0.0],
    [0.23, -0.195],
    [0.366, -0.428],
    [0.401, -0.665],
];
const ARM_STEPS: usize = 16;

fn arm_path(side: f64) -> Line {
    let point = |[a, b, c, d]: [P; 4], t: f64| {
        let u = 1.0 - t;
        let along = |k: usize| {
            u * u * u * a[k] + 3.0 * u * u * t * b[k] + 3.0 * u * t * t * c[k] + t * t * t * d[k]
        };
        [side * along(0), along(1)]
    };
    let curve = |controls: [P; 4], first: usize| {
        (first..=ARM_STEPS).map(move |i| point(controls, i as f64 / ARM_STEPS as f64))
    };
    curve([ARM[0], ARM[1], ARM[2], ARM[3]], 0)
        .chain(curve([ARM[3], ARM[4], ARM[5], ARM[6]], 1))
        .collect()
}

fn bowl(side: f64) -> Line {
    (0..=BOWL_STEPS)
        .map(|i| {
            let t = (i as f64 / BOWL_STEPS as f64) * 2.0 * PI;
            [
                side * BOWL_AT[0] + t.cos() * BOWL_RADIUS,
                BOWL_AT[1] + t.sin() * BOWL_RADIUS,
            ]
        })
        .collect()
}

pub fn cbrn_contaminated_area_paint(feature: &Feature, _context: &Context) -> Vec<Paint> {
    if feature.geometry.as_polygon().is_none() {
        return Vec::new();
    }
    vec![Paint::fill_stroke(
        feature.geometry.clone(),
        Fill {
            color: HAZARD_YELLOW.with_opacity(0.3),
            pattern: Some(Hatch {
                cross: false,
                color: HAZARD_YELLOW,
                size_px: 10.0,
                line_width_px: 2.0,
            }),
        },
        line_stroke(line_color_of(feature)),
    )]
}

pub fn cbrn_mark_paint(
    letter: &'static str,
    toxic: bool,
    base: Painter,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let Some(center) = feature.geometry.as_point() else {
        return base(feature, context);
    };
    let color = line_color_of(feature);
    let samples = sample_segments(&EDGES);
    let scale = fit_symbol_scale(feature, center, HALF_WIDTH, HALF_HEIGHT, &samples) * INSET;
    let at = |[x, y]: P| [center[0] + x * scale, center[1] + y * scale];
    let mark = |path: Line| -> Line {
        path.into_iter()
            .map(|[x, y]| at([x * MARK_HALF_WIDTH, y * MARK_HALF_WIDTH + CROSS_Y]))
            .collect()
    };
    let letter_paint = |text: &'static str, y: f64, divisor: f64| {
        Paint::text(
            at([0.0, y]),
            Text {
                halo: Some(halo()),
                align: Some(Align::Center),
                baseline: Some(Baseline::Middle),
                scale: Some((HALF_HEIGHT * scale) / (context.resolution * divisor)),
                ..Text::new(text, FONT, color)
            },
        )
    };
    let lift = HALF_HEIGHT * scale + (LABEL_CLEARANCE_PX + LABEL_BLOCK_PX) * context.resolution;
    let pad = LABEL_CLEARANCE_PX * context.resolution;
    let mut paints = base(&lifted_anchor(feature, lift, pad), context);
    paints.push(Paint::fill_stroke(
        Geom::Polygon(vec![TRIANGLE.map(at).to_vec()]),
        Fill::new(Color::WHITE),
        line_stroke(color),
    ));
    paints.push(letter_paint(letter, LETTER_Y, LETTER_DIVISOR));
    let stem_px = (STEM_WIDTH * MARK_HALF_WIDTH * scale) / context.resolution;
    let stem = Stroke::new(color, stem_px).cap(Cap::Butt).join(Join::Round);
    paints.extend(
        [-1.0, 1.0].map(|side| Paint::stroke(Geom::LineString(mark(arm_path(side))), stem.clone())),
    );
    paints.extend(
        [-1.0, 1.0]
            .map(|side| Paint::fill(Geom::Polygon(vec![mark(bowl(side))]), Fill::new(color))),
    );
    if toxic {
        paints.push(letter_paint("T", TOXIC_LETTER_Y, TOXIC_LETTER_DIVISOR));
    }
    paints
}
