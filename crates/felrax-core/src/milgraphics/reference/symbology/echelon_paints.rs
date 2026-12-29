use crate::milgraphics::reference::core::js::hypot;
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::dash_fit::PLANNED_DASH_PX;
use crate::milgraphics::reference::symbology::decorations::{
    Gap, cut_gap_along_path, decoration_scale, gap_fits, joined_at_seam, lerp, path_length,
    run_vector, segment_length, split_at_corners, split_path_around_all,
};
use crate::milgraphics::reference::symbology::label_fit::label_gap_px;
use crate::milgraphics::reference::symbology::paint_functions::{
    area_outline_paint, label_text, line_color_of, scale_of,
};
use crate::milgraphics::reference::symbology::style::{FONT, LINE_WIDTH, line_stroke};
use crate::milgraphics::reference::types::{
    Circle, Color, Context, Echelon, Feature, Fill, Geom, Line, P, Paint, Stroke, Text,
};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4, PI, SQRT_2};

const ECHELON_GAP_PX: f64 = 10.0;
const ECHELON_OPENING_MIDPOINT: f64 = 0.5;
const ECHELON_DOT_RADIUS_PX: f64 = 5.0;
const ECHELON_SPACING_PX: f64 = 12.0;
const ECHELON_HALF_LENGTH_PX: f64 = 10.0;
const ECHELON_CROSS_GAP_PX: f64 = 2.0;
const TEAM_CIRCLE_SIDES: u8 = 24;
const TEAM_RADIUS_SHARE: f64 = 1.4;
const TEAM_SLASH_REACH: f64 = 1.4;
const ECHELON_SPAN_SHARE: f64 = 0.2;
const ECHELON_FACING: P = [0.0, -1.0];
const CROSS_TIE_PX: f64 = 10.0;
const MAX_CROSS_TIES: f64 = 200_000.0;
const UXO_GAP_WIDTH_PX: f64 = 40.0;

#[derive(Debug, Clone, Copy)]
pub struct EchelonRun {
    pub along: P,
    pub echelon: Option<Echelon>,
    pub color: Color,
    pub scale: f64,
    pub resolution: f64,
}

impl EchelonRun {
    pub fn width_px(&self) -> f64 {
        along_extent_px(&self.marks([0.0, 0.0]), [0.0, 0.0], self)
    }

    pub fn marks(&self, middle: P) -> Vec<Paint> {
        let length = hypot(self.along[0], self.along[1]);
        let Some(echelon) = self.echelon.filter(|_| length > 0.0) else {
            return Vec::new();
        };
        let allowed_px = (ECHELON_SPAN_SHARE * length) / self.resolution;
        let mut current = *self;
        let mut marks = current.drawn(middle, echelon);
        for _ in 0..3 {
            let extent_px = along_extent_px(&marks, middle, self);
            if extent_px <= allowed_px || extent_px <= 0.0 {
                break;
            }
            current.scale *= allowed_px / extent_px;
            marks = current.drawn(middle, echelon);
        }
        marks
    }

    fn unit(&self) -> P {
        let length = hypot(self.along[0], self.along[1]);
        [self.along[0] / length, self.along[1] / length]
    }

    fn line(&self, line: Line) -> Paint {
        Paint::stroke(
            Geom::LineString(line),
            Stroke {
                always_solid: true,
                ..line_stroke(self.color)
            },
        )
    }

    fn centered(&self, [x, y]: P, [vx, vy]: P, half: f64) -> Paint {
        self.line(vec![
            [x - vx * half, y - vy * half],
            [x + vx * half, y + vy * half],
        ])
    }

    fn drawn(&self, middle: P, echelon: Echelon) -> Vec<Paint> {
        let [ux, uy] = self.unit();
        let unit = self.scale * self.resolution;
        let half = ECHELON_HALF_LENGTH_PX * unit;
        let along = |distance: f64| [middle[0] + ux * distance, middle[1] + uy * distance];
        let spaced = |offset: f64| along(ECHELON_SPACING_PX * unit * offset);
        let dots = |offsets: &[f64]| -> Vec<Paint> {
            offsets
                .iter()
                .map(|&offset| Paint {
                    circle: Some(Circle {
                        radius_px: ECHELON_DOT_RADIUS_PX * self.scale,
                        fill: Some(Fill::new(self.color)),
                        stroke: None,
                    }),
                    ..Paint::new(Geom::Point(spaced(offset)))
                })
                .collect()
        };
        let bars = |offsets: &[f64]| -> Vec<Paint> {
            offsets
                .iter()
                .map(|&offset| self.centered(spaced(offset), [-uy, ux], half))
                .collect()
        };
        let crosses = |count: u8| -> Vec<Paint> {
            let ink = LINE_WIDTH * SQRT_2 * self.resolution;
            let step = half * SQRT_2 + ECHELON_CROSS_GAP_PX * unit + ink;
            let (sin, cos) = FRAC_PI_4.sin_cos();
            (0..count)
                .flat_map(|i| {
                    let at = along(step * (f64::from(i) - (f64::from(count) - 1.0) / 2.0));
                    [
                        self.centered(at, [ux * cos - uy * sin, ux * sin + uy * cos], half),
                        self.centered(at, [ux * cos + uy * sin, -ux * sin + uy * cos], half),
                    ]
                })
                .collect()
        };
        match echelon {
            Echelon::TeamCrew => self.team(middle),
            Echelon::Squad => dots(&[0.0]),
            Echelon::Section => dots(&[-1.0, 1.0]),
            Echelon::Platoon => dots(&[-1.0, 0.0, 1.0]),
            Echelon::Company => bars(&[0.0]),
            Echelon::Battalion => bars(&[-1.0, 1.0]),
            Echelon::Regiment => bars(&[-1.0, 0.0, 1.0]),
            Echelon::Brigade => crosses(1),
            Echelon::Division => crosses(2),
            Echelon::Corps => crosses(3),
            Echelon::Army => crosses(4),
            Echelon::ArmyGroup => crosses(5),
            Echelon::Region => crosses(6),
            Echelon::Command => {
                let half = half * FRAC_PI_4.cos();
                let step = half * 2.0 + ECHELON_CROSS_GAP_PX * unit + LINE_WIDTH * self.resolution;
                [-0.5, 0.5]
                    .into_iter()
                    .flat_map(|offset| {
                        let at = along(step * offset);
                        [
                            self.centered(at, [ux, uy], half),
                            self.centered(at, [-uy, ux], half),
                        ]
                    })
                    .collect()
            }
        }
    }

    fn team(&self, middle: P) -> Vec<Paint> {
        let [ux, uy] = self.unit();
        let radius = ECHELON_DOT_RADIUS_PX * TEAM_RADIUS_SHARE * self.scale * self.resolution;
        let mut ring: Line = (0..TEAM_CIRCLE_SIDES)
            .map(|i| {
                let (sin, cos) =
                    (((f64::from(i) / f64::from(TEAM_CIRCLE_SIDES)) * 2.0) * PI).sin_cos();
                [middle[0] + radius * cos, middle[1] + radius * sin]
            })
            .collect();
        ring.push(ring[0]);
        let slash = [(ux - uy) * FRAC_1_SQRT_2, (ux + uy) * FRAC_1_SQRT_2];
        vec![
            self.line(ring),
            self.centered(middle, slash, radius * TEAM_SLASH_REACH),
        ]
    }
}

fn along_extent_px(marks: &[Paint], middle: P, run: &EchelonRun) -> f64 {
    if marks.is_empty() {
        return 0.0;
    }
    let [ux, uy] = run.unit();
    let mut reach = 0.0_f64;
    for mark in marks {
        let ink = mark.circle.as_ref().map_or(0.0, |circle| circle.radius_px);
        mark.geometry.each(&mut |[x, y]| {
            let along = ((x - middle[0]) * ux + (y - middle[1]) * uy) / run.resolution;
            reach = reach.max(along.abs() + ink);
        });
    }
    reach * 2.0
}

struct Opened {
    outline: Vec<Line>,
    marks: Vec<Paint>,
}

fn ring_winding(ring: &[P]) -> f64 {
    let mut twice_area = 0.0;
    for pair in ring.windows(2) {
        twice_area += pair[0][0] * pair[1][1] - pair[1][0] * pair[0][1];
    }
    if twice_area < 0.0 { -1.0 } else { 1.0 }
}

fn opening_index(ring: &[P], facing: P) -> Option<usize> {
    let winding = ring_winding(ring);
    let mut best = f64::NEG_INFINITY;
    let mut found = None;
    for (i, pair) in ring.windows(2).enumerate() {
        let (dx, dy) = (pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
        let length = hypot(dx, dy);
        if length == 0.0 {
            continue;
        }
        let dot = (winding * (dy * facing[0] - dx * facing[1])) / length;
        if dot > best {
            best = dot;
            found = Some(i);
        }
    }
    found
}

fn opened_outline(feature: &Feature, context: &Context) -> Option<Opened> {
    let ring = outer_ring(feature)?;
    let open_index = opening_index(ring, ECHELON_FACING)?;
    let along = run_vector(ring, open_index, ECHELON_OPENING_MIDPOINT, true);
    if along == [0.0, 0.0] {
        return None;
    }
    let scale = scale_of(feature, context);
    let run = EchelonRun {
        along,
        echelon: feature.props.echelon,
        color: line_color_of(feature),
        scale,
        resolution: context.resolution,
    };
    let sides = ring.len() - 1;
    let k = sides / 2;
    let walk: Line = (0..=sides)
        .map(|j| ring[(open_index + sides - k + j) % sides])
        .collect();
    let half_gap =
        (run.width_px() / 2.0 + label_gap_px(ECHELON_GAP_PX, scale)) * context.resolution;
    let cut = cut_gap_along_path(&walk, k, ECHELON_OPENING_MIDPOINT, half_gap);
    let marks = run.marks(cut.center);
    let mut joined = cut.after;
    joined.extend(cut.before.into_iter().skip(1));
    let mut outline = split_at_corners(&joined);
    outline.retain(|run| run.len() > 1);
    Some(Opened { outline, marks })
}

fn cross_ties(outline: &[Line], resolution: f64, color: Color) -> Vec<Paint> {
    let scale = decoration_scale(&outline.concat(), true, resolution, CROSS_TIE_PX);
    let spacing = CROSS_TIE_PX * scale * resolution;
    let expected: f64 = outline.iter().map(|run| path_length(run) / spacing).sum();
    if scale <= 0.0 || expected > MAX_CROSS_TIES {
        return Vec::new();
    }
    let mut paints = Vec::new();
    for run in outline {
        let (mut traveled, mut last_tie) = (0.0, 0.0);
        for pair in run.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let length = hypot(dx, dy);
            if length == 0.0 {
                continue;
            }
            let end = traveled + length;
            while last_tie + spacing <= end {
                last_tie += spacing;
                if last_tie < traveled {
                    continue;
                }
                let [x, y] = lerp(a, b, (last_tie - traveled) / length);
                paints.push(Paint::stroke(
                    Geom::LineString(vec![
                        [x, y],
                        [x + (-dy / length) * spacing, y + (dx / length) * spacing],
                    ]),
                    line_stroke(color),
                ));
            }
            traveled = end;
        }
    }
    paints
}

fn outer_ring(feature: &Feature) -> Option<&Line> {
    feature.geometry.as_polygon()?.first()
}

pub fn base_outline_paint(_name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    if feature.props.echelon.is_some() {
        battle_position_paint(false, feature, context)
    } else {
        area_outline_paint(feature, context)
    }
}

pub fn battle_position_paint(
    always_dashed: bool,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let Some(Opened { outline, marks }) = opened_outline(feature, context) else {
        return Vec::new();
    };
    let mut stroke = line_stroke(line_color_of(feature));
    if always_dashed {
        stroke = stroke.dashed(&PLANNED_DASH_PX);
    }
    let mut paints = vec![Paint::stroke(Geom::MultiLineString(outline), stroke)];
    paints.extend(marks);
    paints
}

pub fn strong_point_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(Opened { outline, marks }) = opened_outline(feature, context) else {
        return Vec::new();
    };
    let color = line_color_of(feature);
    let ties = cross_ties(&outline, context.resolution, color);
    let mut paints = vec![Paint::stroke(
        Geom::MultiLineString(outline),
        line_stroke(color),
    )];
    paints.extend(marks);
    paints.extend(ties);
    paints
}

fn outermost_segments(ring: &[P], rotation: f64) -> Option<(usize, usize)> {
    let (sin, cos) = rotation.sin_cos();
    let (mut highest, mut lowest) = (f64::NEG_INFINITY, f64::INFINITY);
    let (mut max_index, mut min_index) = (None, None);
    for (i, pair) in ring.windows(2).enumerate() {
        let mid_x = (pair[0][0] + pair[1][0]) / 2.0;
        let mid_y = (pair[0][1] + pair[1][1]) / 2.0;
        let projection = mid_x * cos + mid_y * sin;
        if projection > highest {
            highest = projection;
            max_index = Some(i);
        }
        if projection < lowest {
            lowest = projection;
            min_index = Some(i);
        }
    }
    max_index.zip(min_index).filter(|(max, min)| max != min)
}

pub fn unexploded_ordnance_area_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(ring) = outer_ring(feature).filter(|ring| ring.len() >= 3) else {
        return Vec::new();
    };
    let stroke = line_stroke(line_color_of(feature));
    let rotation = feature.props.rotation.unwrap_or(0.0);
    let Some((max_index, min_index)) = outermost_segments(ring, rotation) else {
        return vec![Paint::stroke(Geom::Polygon(vec![ring.clone()]), stroke)];
    };
    let sides = ring.len() - 1;
    let start = (max_index + (min_index + sides - max_index) % sides / 2) % sides;
    let walk: Line = (0..=sides).map(|j| ring[(start + j) % sides]).collect();
    let half_gap = (UXO_GAP_WIDTH_PX * context.resolution) / 2.0;
    let mut gaps = Vec::new();
    let mut paints = Vec::new();
    for i in [max_index, min_index] {
        if !gap_fits(ring, i, 0.5, half_gap, true) {
            continue;
        }
        let (a, b) = (ring[i], ring[i + 1]);
        let along = (i + sides - start) % sides;
        gaps.push(Gap {
            at: path_length(&walk[..=along]) + segment_length(a, b) * 0.5,
            half_gap,
        });
        paints.push(Paint::text(
            lerp(a, b, 0.5),
            Text {
                scale: Some(scale_of(feature, context)),
                ..label_text("UXO", FONT)
            },
        ));
    }
    let runs = if gaps.is_empty() {
        vec![walk]
    } else {
        joined_at_seam(split_path_around_all(&walk, &gaps), &walk)
    };
    let mut outline: Vec<Line> = runs.iter().flat_map(|run| split_at_corners(run)).collect();
    outline.retain(|run| run.len() > 1);
    paints.push(Paint::stroke(Geom::MultiLineString(outline), stroke));
    paints
}
