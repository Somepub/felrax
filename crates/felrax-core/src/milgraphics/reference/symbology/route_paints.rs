use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::decorations::{
    lerp, offset_above, offset_below, path_length, projected_mid_segment, text_width,
    upright_rotation,
};
use crate::milgraphics::reference::symbology::label_fit::{cap_label_to_span, label_gap_px};
use crate::milgraphics::reference::symbology::paint_functions::{
    LABEL_COLOR, centered_label, full_label, label_text, legible_designation, line_color_of,
    scale_of,
};
use crate::milgraphics::reference::symbology::style::{FONT, LINE_WIDTH, line_stroke};
use crate::milgraphics::reference::types::{
    Align, Baseline, Context, Feature, Fill, Geom, P, Paint, RouteDirection, Stroke, Text,
};

const LABEL_GAP_PX: f64 = 8.0;
const ARROW_WIDTH_PX: f64 = LINE_WIDTH / 2.0;
const ARROW_BASE_PX: f64 = 14.0;
const ARROW_ROW_PITCH_PX: f64 = 12.0;
const ARROW_HEAD_LENGTH_PX: f64 = 10.0;
const ARROW_HEAD_HALF_PX: f64 = 5.0;
const ARROW_LABEL_GAP_PX: f64 = 11.0;
const ARROW_MIN_SPAN_PX: f64 = 56.0;
const ALTERNATING: &str = "ALT";
const ALTERNATING_GAP_PX: f64 = 5.0;
const ALTERNATING_ARM_PX: f64 = 26.0;

struct Figure {
    anchor: P,
    a: P,
    b: P,
    rotation: f64,
    scale: f64,
    resolution: f64,
}

impl Figure {
    fn at(&self, up_px: f64, along_px: f64) -> P {
        let [x, y] = offset_above(self.anchor, self.a, self.b, self.resolution, up_px);
        let along = along_px * self.resolution;
        let (uy, ux) = (-self.rotation).sin_cos();
        [x + ux * along, y + uy * along]
    }

    fn arrow(&self, row_px: f64, from_px: f64, to_px: f64) -> [Paint; 2] {
        let head = ARROW_HEAD_LENGTH_PX * self.scale;
        let half = ARROW_HEAD_HALF_PX * self.scale;
        let base = self.at(row_px, to_px + if from_px > to_px { head } else { -head });
        let tip = self.at(row_px, to_px);
        let left = offset_above(base, self.a, self.b, self.resolution, half);
        let right = offset_below(base, self.a, self.b, self.resolution, half);
        [
            Paint::stroke(
                Geom::LineString(vec![self.at(row_px, from_px), tip]),
                Stroke {
                    always_solid: true,
                    ..Stroke::new(LABEL_COLOR, ARROW_WIDTH_PX)
                },
            ),
            Paint::fill(
                Geom::Polygon(vec![vec![tip, left, right, tip]]),
                Fill::new(LABEL_COLOR),
            ),
        ]
    }

    fn arrows(&self, direction: RouteDirection, label_px: f64) -> Vec<Paint> {
        let row = ARROW_BASE_PX * self.scale;
        let alternating_px = text_width(ALTERNATING, FONT, self.scale);
        let shortest = match direction {
            RouteDirection::Alternating => {
                alternating_px + 2.0 * (ALTERNATING_GAP_PX + ALTERNATING_ARM_PX) * self.scale
            }
            _ => ARROW_MIN_SPAN_PX * self.scale,
        };
        let half = label_px.max(shortest) / 2.0;
        match direction {
            RouteDirection::OneWay => self.arrow(row, -half, half).to_vec(),
            RouteDirection::TwoWay => {
                let upper = (ARROW_BASE_PX + ARROW_ROW_PITCH_PX) * self.scale;
                [self.arrow(row, half, -half), self.arrow(upper, -half, half)].concat()
            }
            RouteDirection::Alternating => {
                let inner = alternating_px / 2.0 + ALTERNATING_GAP_PX * self.scale;
                let mut paints =
                    [self.arrow(row, inner, half), self.arrow(row, -inner, -half)].concat();
                paints.push(centered_label(
                    self.at(row, 0.0),
                    ALTERNATING,
                    FONT,
                    self.scale,
                    Some(self.rotation),
                ));
                paints
            }
        }
    }

    fn label_offset_px(&self, direction: Option<RouteDirection>, text_scale: f64) -> f64 {
        let Some(direction) = direction else {
            return label_gap_px(LABEL_GAP_PX, text_scale);
        };
        let rows = if direction == RouteDirection::TwoWay {
            ARROW_BASE_PX + ARROW_ROW_PITCH_PX
        } else {
            ARROW_BASE_PX
        };
        rows * self.scale + ARROW_HEAD_HALF_PX * self.scale + ARROW_LABEL_GAP_PX * self.scale
    }
}

pub fn route_control_measure_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(coords) = feature.geometry.as_line().filter(|line| line.len() >= 2) else {
        return Vec::new();
    };
    let full = full_label(name, feature.designation());
    let route_px = path_length(coords) / context.resolution;
    let scale = cap_label_to_span(&full, FONT, scale_of(feature, context), route_px);
    let (text, text_scale) = legible_designation(full, name.label(), scale, FONT, route_px);
    let (index, t) = projected_mid_segment(coords);
    let (a, b) = (coords[index], coords[index + 1]);
    let figure = Figure {
        anchor: lerp(a, b, t),
        a,
        b,
        rotation: upright_rotation(a, b),
        scale,
        resolution: context.resolution,
    };
    let direction = feature.props.direction;
    let mut paints = Vec::new();
    if let Some(direction) = direction {
        let label_px = if text.is_empty() {
            0.0
        } else {
            text_width(&text, FONT, text_scale)
        };
        paints = figure.arrows(direction, label_px);
    }
    if !text.is_empty() {
        paints.push(Paint::text(
            figure.at(figure.label_offset_px(direction, text_scale), 0.0),
            Text {
                rotation: Some(figure.rotation),
                align: Some(Align::Center),
                baseline: Some(Baseline::Bottom),
                scale: Some(text_scale),
                ..label_text(text, FONT)
            },
        ));
    }
    paints.push(Paint::stroke(
        feature.geometry.clone(),
        line_stroke(line_color_of(feature)),
    ));
    paints
}
