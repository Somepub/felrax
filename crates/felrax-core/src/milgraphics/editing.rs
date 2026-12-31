use crate::milgraphics::placement::with_readable_first_segment;
use crate::milgraphics::reference::core::anchors::{local_of, rectangle_from_axis, to_degrees};
use crate::milgraphics::reference::core::axis_width::{
    axis_of, ends_with_width_point, half_width_from_base, with_width_point,
};
use crate::milgraphics::reference::core::drawn_anchors::{
    DrawnFrame, clamp_envelopment_bend, clamp_turn_bend, drawn_anchor_frame, drawn_anchors,
};
use crate::milgraphics::reference::core::families::{
    carries_width_point_in_base, is_rectangular, uses_drawn_anchors,
};
use crate::milgraphics::reference::core::handles::{
    RESERVED_LEAD_PX, anchor_vertex, can_resize, can_rotate, line_anchor, line_pivot,
    only_stretches, ring_anchor,
};
use crate::milgraphics::reference::core::mercator::{
    ground_length, latitude_from_mercator_y, lon_lat_to_mercator, mercator_to_lon_lat,
    projected_length,
};
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::engine::{
    RADAR_START_SHARE, RECTANGLE_LENGTH_SHARE, base_length_meters,
};
use crate::milgraphics::reference::graphics::movement::UNSTATED_HALF_WIDTH_METERS;
use crate::milgraphics::reference::name::{BaseKind, Name};
use crate::milgraphics::reference::types::{Geom, Line, P};
use crate::milgraphics::render::{drawn_width, has_no_arrow, saved_as_circle};
use crate::milgraphics::{Cp, GraphicKind, GraphicSidc, entries};

#[cfg(test)]
mod tests;

const MIN_SCALE: f64 = 0.05;
const PIVOT_GRAB_SHARE: f64 = 0.02;
const MIN_RADIUS_METERS: f64 = 100.0;
const MIN_HALF_WIDTH_METERS: f64 = 1.0;
const MIN_RECTANGLE_LENGTH: f64 = 1.0;
const ARROW_CORNER_SHARE: f64 = 0.5;
const BAND_SEPARATION: f64 = 0.02;
const ENVELOPMENT_FLIP_SHARE: f64 = 0.25;
const MOST_FIXED_POINTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Centered,
    Ring,
    Rectangle,
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Fixed,
    Vertex(usize),
    Stretch,
    Width,
    RectangleEnd(usize),
    Extend,
    Reach,
    Bend,
    Range(usize),
}

#[derive(Debug, Clone, Copy)]
pub struct GraphicGrip {
    pub at: Cp,
    role: Role,
}

impl GraphicGrip {
    pub fn is_fixed(&self) -> bool {
        self.role == Role::Fixed
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditableGraphic {
    graphic: GraphicSidc,
    name: Option<Name>,
    shape: Shape,
    points: Line,
    drawing_resolution: f64,
    width: Option<f64>,
}

fn projected(point: Cp) -> P {
    [point.x, -point.y]
}

fn located(line: &[P]) -> Line {
    line.iter().copied().map(mercator_to_lon_lat).collect()
}

fn on_map(line: &[P]) -> Line {
    line.iter().copied().map(lon_lat_to_mercator).collect()
}

fn middle(a: P, b: P) -> P {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn apart(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn moved(point: P, from: P, to: P) -> P {
    [point[0] + to[0] - from[0], point[1] + to[1] - from[1]]
}

fn nearest_on(start: P, end: P, at: P) -> (P, f64) {
    let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
    let squared = dx * dx + dy * dy;
    let share = if squared > 0.0 {
        (((at[0] - start[0]) * dx + (at[1] - start[1]) * dy) / squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ([start[0] + share * dx, start[1] + share * dy], share)
}

fn off_axis(axis: &[P], at: P) -> Option<(f64, f64)> {
    let edge = axis.windows(2).min_by(|a, b| {
        let reach = |edge: &[P]| apart(nearest_on(edge[0], edge[1], at).0, at);
        reach(a).total_cmp(&reach(b))
    })?;
    let (dx, dy) = (edge[1][0] - edge[0][0], edge[1][1] - edge[0][1]);
    let length = dx.hypot(dy);
    (length > 0.0).then(|| {
        let across = ((at[1] - edge[0][1]) * dx - (at[0] - edge[0][0]) * dy) / length;
        (across.abs(), latitude_from_mercator_y(edge[0][1]))
    })
}

impl EditableGraphic {
    pub fn new(
        graphic: GraphicSidc,
        points: &[Cp],
        drawing_resolution: f64,
        width: f64,
    ) -> Option<Self> {
        let name = graphic.entry_index().and_then(entries::reference_name);
        let mut line: Line = points.iter().copied().map(projected).collect();
        if line.iter().flatten().any(|value| !value.is_finite()) {
            return None;
        }
        line.dedup();
        let kind = match name {
            Some(name) if is_rectangular(name) => GraphicKind::Area,
            Some(name) if saved_as_circle(name) && line.len() == 2 => GraphicKind::Point,
            Some(name) => match name.base_kind() {
                BaseKind::Point => GraphicKind::Point,
                BaseKind::Polygon => GraphicKind::Area,
                BaseKind::Line => GraphicKind::Line,
            },
            None => graphic.kind(),
        };
        if kind == GraphicKind::Area && line.len() > 1 && line.first() == line.last() {
            line.pop();
        }
        let least = match kind {
            GraphicKind::Point => 1,
            GraphicKind::Line => 2,
            GraphicKind::Area => 3,
        };
        if name.is_some_and(is_rectangular) && line.len() == 2 {
            let axis = located(&line);
            let length = base_length_meters(&Geom::LineString(axis.clone()));
            line = on_map(&rectangle_from_axis(
                axis[0],
                axis[1],
                length * RECTANGLE_LENGTH_SHARE,
            ));
            line.pop();
        }
        if line.len() < least {
            return None;
        }
        if let Some(name) = name.filter(|&name| uses_drawn_anchors(name)) {
            let frame = drawn_anchor_frame(name, &located(&line))?;
            line = on_map(&drawn_anchors(name, &frame)?);
        }
        let shape = match kind {
            GraphicKind::Point => Shape::Centered,
            GraphicKind::Area if name.is_some_and(is_rectangular) && line.len() == 4 => {
                Shape::Rectangle
            }
            GraphicKind::Area => Shape::Ring,
            GraphicKind::Line => Shape::Line,
        };
        let width = Some(width)
            .filter(|width| width.is_finite() && *width > 0.0)
            .or_else(|| drawn_width(name?, points));
        Some(Self {
            graphic,
            name,
            shape,
            points: line,
            drawing_resolution,
            width,
        })
    }

    pub fn control_points(&self) -> Vec<Cp> {
        self.points.iter().map(|&[x, y]| Cp::new(x, -y)).collect()
    }

    pub fn drawing_resolution(&self) -> f64 {
        self.drawing_resolution
    }

    pub fn width(&self) -> f64 {
        self.width.unwrap_or_default()
    }

    pub fn is_icon(&self) -> bool {
        self.shape == Shape::Centered && self.points.len() == 1
    }

    pub fn can_rotate(&self) -> bool {
        !self.is_icon() && self.name.is_none_or(can_rotate)
    }

    pub fn can_resize(&self) -> bool {
        !self.is_icon() && self.name.is_none_or(can_resize)
    }

    pub fn stretches_from_its_lines(&self) -> bool {
        (self.shape == Shape::Centered && !self.is_icon()) || self.name.is_some_and(only_stretches)
    }

    pub fn grips(&self) -> Vec<GraphicGrip> {
        let grip = |[x, y]: P, role| GraphicGrip {
            at: Cp::new(x, -y),
            role,
        };
        let vertices = |line: &[P]| -> Vec<_> {
            let fixed = self.name.and_then(anchor_vertex);
            let role = |index| match fixed {
                Some(fixed) if fixed == index => Role::Fixed,
                _ => Role::Vertex(index),
            };
            (0..)
                .zip(line)
                .map(|(at, &point)| grip(point, role(at)))
                .collect()
        };
        match self.shape {
            Shape::Centered if self.is_icon() => vec![grip(self.points[0], Role::Vertex(0))],
            Shape::Centered if self.name == Some(Name::RadarSearchDoctrine) => {
                let (near, far) = self.ranges();
                vec![
                    grip(self.points[0], Role::Fixed),
                    grip(self.at_range(near), Role::Range(0)),
                    grip(self.at_range(far), Role::Range(1)),
                ]
            }
            Shape::Centered => {
                let mut grips = vec![
                    grip(self.points[0], Role::Fixed),
                    grip(self.points[1], Role::Stretch),
                ];
                grips.extend(self.side().map(|side| grip(side, Role::Width)));
                grips
            }
            Shape::Ring => vertices(&self.points),
            Shape::Rectangle => {
                let [start, end] = self.rectangle_axis();
                vec![
                    grip(start, Role::RectangleEnd(0)),
                    grip(end, Role::RectangleEnd(1)),
                    grip(middle(self.points[2], self.points[3]), Role::Width),
                ]
            }
            Shape::Line => {
                let axis = self.axis();
                match self.name {
                    Some(Name::Turn | Name::TacticalTurn) => vec![
                        grip(axis[0], Role::Reach),
                        grip(axis[1], Role::Extend),
                        grip(axis[2], Role::Bend),
                    ],
                    Some(Name::Envelopment) => vec![
                        grip(axis[0], Role::Extend),
                        grip(axis[1], Role::Reach),
                        grip(axis[2], Role::Bend),
                    ],
                    Some(name) if only_stretches(name) => {
                        vec![grip(axis[axis.len() - 1], Role::Stretch)]
                    }
                    _ => {
                        let mut grips = vertices(axis);
                        if axis.len() < self.points.len() {
                            grips.push(grip(self.points[axis.len()], Role::Width));
                        }
                        grips.extend(self.side().map(|side| grip(side, Role::Width)));
                        grips
                    }
                }
            }
        }
    }

    pub fn translated(&self, from: Cp, to: Cp) -> Self {
        let (from, to) = (projected(from), projected(to));
        let mut next = self.clone();
        for point in &mut next.points {
            *point = moved(*point, from, to);
        }
        if self.shape == Shape::Centered {
            let latitude = |points: &[P]| latitude_from_mercator_y(points[0][1]);
            let scale = projected_length(1.0, latitude(&next.points))
                * ground_length(1.0, latitude(&self.points));
            next.spread_from(next.points[0], scale);
        }
        next.settled_like(self)
    }

    pub fn rotated(&self, from: Cp, to: Cp) -> Self {
        let (from, to) = (projected(from), projected(to));
        let pivot = match (self.shape, self.name) {
            (Shape::Line, Some(name)) => line_pivot(name, &self.points),
            _ => self.anchor(),
        };
        let angle = |at: P| (at[1] - pivot[1]).atan2(at[0] - pivot[0]);
        let on_pivot = apart(from, pivot) <= PIVOT_GRAB_SHARE * self.span();
        let turn = angle(to) - if on_pivot { 0.0 } else { angle(from) };
        if !turn.is_finite() || turn == 0.0 || !self.can_rotate() {
            return self.clone();
        }
        let mut next = self.clone();
        let (sin, cos) = turn.sin_cos();
        for point in &mut next.points {
            let (dx, dy) = (point[0] - pivot[0], point[1] - pivot[1]);
            *point = [
                pivot[0] + dx * cos - dy * sin,
                pivot[1] + dx * sin + dy * cos,
            ];
        }
        next.settled_like(self)
    }

    pub fn resized(&self, from: Cp, to: Cp) -> Self {
        if !self.can_resize() {
            return self.clone();
        }
        self.stretched(from, to)
    }

    pub fn with_grip_moved(&self, grip: usize, from: Cp, to: Cp, resolution: f64) -> Self {
        let Some(grip) = self.grips().get(grip).copied() else {
            return self.clone();
        };
        let at = moved(projected(grip.at), projected(from), projected(to));
        let next = match grip.role {
            Role::Fixed => None,
            Role::Vertex(index) => self.with_vertex_at(index, at, resolution),
            Role::Stretch => return self.stretched(from, to),
            Role::Width => self.with_width_grip_at(projected(from), projected(to)),
            Role::RectangleEnd(end) => self.with_rectangle_end_at(end, at),
            Role::Extend => self.with_far_end_at(at),
            Role::Reach => self.with_reach_to(at),
            Role::Bend => self.with_bend_to(at),
            Role::Range(band) => self.with_range_at(band, at),
        };
        next.unwrap_or_else(|| self.clone())
    }

    pub fn name(&self) -> &str {
        self.graphic.label()
    }

    pub fn takes_new_points(&self) -> bool {
        let most = self.graphic.placement().max_points;
        self.has_free_vertices() && most.is_none_or(|most| self.axis().len() < most)
    }

    pub fn insertion_at(&self, at: Cp, reach: f64, resolution: f64) -> Option<(usize, Cp)> {
        if !self.takes_new_points() {
            return None;
        }
        let path = self.axis();
        let at = projected(at);
        let closing = (self.shape == Shape::Ring).then(|| [path[path.len() - 1], path[0]]);
        let edges = path
            .windows(2)
            .map(|edge| [edge[0], edge[1]])
            .chain(closing);
        let (index, on_edge, share) = (1..)
            .zip(edges)
            .map(|(index, [start, end])| {
                let (on_edge, share) = nearest_on(start, end, at);
                (index, on_edge, share)
            })
            .min_by(|a, b| apart(a.1, at).total_cmp(&apart(b.1, at)))
            .filter(|(_, on_edge, _)| apart(*on_edge, at) <= reach)?;
        if self.name == Some(Name::Abatis) {
            let lengths: Vec<_> = path
                .windows(2)
                .map(|edge| apart(edge[0], edge[1]))
                .collect();
            let along = lengths[..index - 1].iter().sum::<f64>() + lengths[index - 1] * share;
            let total: f64 = lengths.iter().sum();
            if along <= (RESERVED_LEAD_PX * resolution).min(total / 2.0) {
                return None;
            }
        }
        Some((index, Cp::new(on_edge[0], -on_edge[1])))
    }

    pub fn with_point_inserted(&self, index: usize, at: Cp) -> Self {
        let mut axis = self.axis().to_vec();
        axis.insert(index.min(axis.len()), projected(at));
        self.with_axis(axis)
    }

    pub fn can_remove(&self, grip: usize) -> bool {
        let least = match self.shape {
            Shape::Ring => 3,
            _ => 2,
        };
        self.has_free_vertices()
            && self.axis().len() > least.max(self.graphic.placement().min_points)
            && matches!(self.grips().get(grip), Some(grip) if matches!(grip.role, Role::Vertex(_)))
    }

    pub fn with_point_removed(&self, grip: usize) -> Self {
        if !self.can_remove(grip) {
            return self.clone();
        }
        let mut axis = self.axis().to_vec();
        axis.remove(grip);
        self.with_axis(axis)
    }

    fn has_free_vertices(&self) -> bool {
        matches!(self.shape, Shape::Ring | Shape::Line)
            && self.name != Some(Name::MinimumSafeDistanceMultipleStrike)
            && !self.name.is_some_and(|name| {
                uses_drawn_anchors(name) || only_stretches(name) || is_rectangular(name)
            })
            && self
                .graphic
                .placement()
                .max_points
                .is_none_or(|most| most > MOST_FIXED_POINTS)
    }

    fn has_width_point(&self) -> bool {
        let Some(name) = self.name.filter(|_| self.shape == Shape::Line) else {
            return false;
        };
        carries_width_point_in_base(name)
            && self.points.len() >= 3
            && (name != Name::FrontalAttack
                || self.points.len() == 3
                || ends_with_width_point(name, &located(&self.points)))
    }

    fn axis(&self) -> &[P] {
        match self.name.filter(|_| self.has_width_point()) {
            Some(name) => axis_of(name, &self.points),
            None => &self.points,
        }
    }

    fn half_width(&self) -> Option<f64> {
        let name = self.name.filter(|_| self.has_width_point())?;
        half_width_from_base(name, &located(&self.points)).filter(|&half| half > 0.0)
    }

    fn unstated_half_width(&self) -> Option<f64> {
        self.name
            .filter(|&name| {
                self.shape == Shape::Line
                    && carries_width_point_in_base(name)
                    && self.points.len() == 2
            })
            .map(|_| UNSTATED_HALF_WIDTH_METERS)
    }

    fn with_axis(&self, axis: Line) -> Self {
        let points = match (
            self.name,
            self.half_width().or_else(|| self.unstated_half_width()),
        ) {
            (Some(name), Some(half)) => on_map(&with_width_point(name, &located(&axis), half)),
            _ => axis,
        };
        Self {
            points,
            ..self.clone()
        }
    }

    fn is_bare_opening(&self) -> bool {
        self.name == Some(Name::Contain) && has_no_arrow(&located(&self.points))
    }

    fn settled_like(mut self, before: &Self) -> Self {
        if before.has_width_point()
            && let Some(name) = self.name
        {
            let line = located(&self.points);
            let half = half_width_from_base(name, &line).filter(|&half| half > 0.0);
            if let Some(half) = half {
                self.points = on_map(&with_width_point(name, axis_of(name, &line), half));
            }
        }
        if before.is_bare_opening() {
            let [first, second] = [self.points[0], self.points[1]].map(mercator_to_lon_lat);
            self.points[2] = lon_lat_to_mercator(turf::midpoint(first, second));
        }
        self
    }

    fn anchor(&self) -> P {
        match (self.shape, self.name) {
            (Shape::Centered, _) => self.points[0],
            (Shape::Ring, _) => ring_anchor(&self.points),
            (Shape::Rectangle, _) => self.rectangle_axis()[0],
            (Shape::Line, Some(name)) => line_anchor(name, &self.points),
            (Shape::Line, None) => self.points[0],
        }
    }

    fn span(&self) -> f64 {
        let across = |axis: usize| {
            let (low, high) = self
                .points
                .iter()
                .map(|point| point[axis])
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
                    (low.min(value), high.max(value))
                });
            high - low
        };
        across(0).hypot(across(1))
    }

    fn spread_from(&mut self, center: P, scale: f64) {
        for point in &mut self.points {
            *point = [
                center[0] + (point[0] - center[0]) * scale,
                center[1] + (point[1] - center[1]) * scale,
            ];
        }
    }

    fn stretched(&self, from: Cp, to: Cp) -> Self {
        let anchor = self.anchor();
        let before = apart(projected(from), anchor);
        if before <= PIVOT_GRAB_SHARE * self.span() {
            return self.clone();
        }
        let mut ratio = (apart(projected(to), anchor) / before).max(MIN_SCALE);
        if !ratio.is_finite() || ratio == 1.0 {
            return self.clone();
        }
        let mut next = self.clone();
        if self.shape == Shape::Centered {
            let least = projected_length(MIN_RADIUS_METERS, latitude_from_mercator_y(anchor[1]));
            let radius = apart(next.points[1], anchor);
            ratio = ratio.max(least.min(radius) / radius);
        }
        next.spread_from(anchor, ratio);
        next.width = next.width.map(|width| width * ratio);
        if matches!(self.shape, Shape::Line | Shape::Rectangle) {
            next.drawing_resolution *= ratio;
        }
        next.settled_like(self)
    }

    fn with_vertex_at(&self, index: usize, at: P, resolution: f64) -> Option<Self> {
        let mut axis = self.axis().to_vec();
        *axis.get_mut(index)? = at;
        if let Some(name) = self.name.filter(|_| self.shape == Shape::Line) {
            axis = on_map(&with_readable_first_segment(
                name,
                located(&axis),
                resolution,
            ));
        }
        let next = self.with_axis(axis);
        Some(if index < 2 {
            next.settled_like(self)
        } else {
            next
        })
    }

    fn side(&self) -> Option<P> {
        let half = self.width? / 2.0;
        let [start, end] = [self.points[0], self.points[1]].map(mercator_to_lon_lat);
        let center = match self.shape {
            Shape::Centered => start,
            _ => mercator_to_lon_lat(middle(self.points[0], self.points[1])),
        };
        let across = turf::bearing(start, end) + 90.0;
        Some(lon_lat_to_mercator(turf::destination(center, half, across)))
    }

    fn with_width_grip_at(&self, from: P, to: P) -> Option<Self> {
        let axis = match self.shape {
            Shape::Rectangle => self.rectangle_axis().to_vec(),
            _ => self.axis().to_vec(),
        };
        let (across, latitude) = off_axis(&axis, to)?;
        let (grabbed, _) = off_axis(&axis, from)?;
        let wider = ground_length(across - grabbed, latitude);
        let widened = |half: f64, share: f64| (half + wider * share).max(MIN_HALF_WIDTH_METERS);
        if self.shape == Shape::Rectangle {
            return Some(self.with_rectangle(
                axis[0],
                axis[1],
                widened(self.rectangle_half(), 1.0),
            ));
        }
        let mut next = self.clone();
        if let Some(width) = self.width {
            next.width = Some(widened(width / 2.0, 1.0) * 2.0);
        } else {
            let half = widened(self.half_width()?, ARROW_CORNER_SHARE);
            next.points = on_map(&with_width_point(self.name?, &located(&axis), half));
        }
        Some(next)
    }

    fn rectangle_axis(&self) -> [P; 2] {
        [
            middle(self.points[0], self.points[3]),
            middle(self.points[1], self.points[2]),
        ]
    }

    fn rectangle_half(&self) -> f64 {
        let corners = located(&self.points);
        turf::distance(corners[0], corners[3]) / 2.0
    }

    fn with_rectangle(&self, start: P, end: P, half: f64) -> Self {
        let [start, end] = [start, end].map(mercator_to_lon_lat);
        let mut points = on_map(&rectangle_from_axis(start, end, half));
        points.pop();
        Self {
            points,
            ..self.clone()
        }
    }

    fn with_rectangle_end_at(&self, end: usize, at: P) -> Option<Self> {
        let axis = self.rectangle_axis();
        let (from, to) = (axis[1 - end], axis[end]);
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let length = dx.hypot(dy);
        if length <= 0.0 {
            return None;
        }
        let along = ((at[0] - from[0]) * dx + (at[1] - from[1]) * dy) / length;
        let along = along.max(MIN_RECTANGLE_LENGTH) / length;
        let held = [from[0] + dx * along, from[1] + dy * along];
        let half = self.rectangle_half();
        Some(match end {
            0 => self.with_rectangle(held, from, half),
            _ => self.with_rectangle(from, held, half),
        })
    }

    fn frame(&self) -> Option<DrawnFrame> {
        drawn_anchor_frame(self.name?, &located(&self.points))
    }

    fn with_frame(&self, frame: DrawnFrame) -> Option<Self> {
        Some(Self {
            points: on_map(&drawn_anchors(self.name?, &frame)?),
            ..self.clone()
        })
    }

    fn with_far_end_at(&self, at: P) -> Option<Self> {
        let at = mercator_to_lon_lat(at);
        let chord = match self.name? {
            Name::Envelopment => [at, mercator_to_lon_lat(self.points[1])],
            _ => [mercator_to_lon_lat(self.points[0]), at],
        };
        let frame = drawn_anchor_frame(self.name?, &chord)?;
        self.with_frame(DrawnFrame {
            bend: self.frame()?.bend,
            ..frame
        })
    }

    fn with_reach_to(&self, at: P) -> Option<Self> {
        let frame = self.frame()?;
        let (along, across) = local_of(frame.center, 0.0, mercator_to_lon_lat(at));
        self.with_frame(DrawnFrame {
            size: along.hypot(across),
            rotation: to_degrees(across.atan2(along)),
            ..frame
        })
    }

    fn with_bend_to(&self, at: P) -> Option<Self> {
        let frame = self.frame()?;
        let angle = frame.rotation.to_radians();
        let (along, across) = local_of(frame.center, angle, mercator_to_lon_lat(at));
        let bend = if self.name? == Name::Envelopment {
            let radius = ((along - frame.size) / 2.0).max(0.0);
            let side = if across.abs() > frame.size * ENVELOPMENT_FLIP_SHARE {
                across
            } else {
                frame.bend.unwrap_or(1.0)
            };
            clamp_envelopment_bend((radius / frame.size).copysign(side))
        } else {
            clamp_turn_bend(-2.0 * across / frame.size)
        };
        self.with_frame(DrawnFrame {
            bend: Some(bend),
            ..frame
        })
    }

    fn ranges(&self) -> (f64, f64) {
        let center = mercator_to_lon_lat(self.points[0]);
        let reach = |to: P| turf::distance(center, mercator_to_lon_lat(to));
        match self.points[..] {
            [_, near, far, ..] => {
                let (near, far) = (reach(near), reach(far));
                (near.min(far), near.max(far))
            }
            _ => {
                let far = ground_length(apart(self.points[0], self.points[1]), center[1]);
                (far * RADAR_START_SHARE, far)
            }
        }
    }

    fn at_range(&self, meters: f64) -> P {
        let (center, rim) = (self.points[0], self.points[1]);
        let length = apart(center, rim).max(f64::MIN_POSITIVE);
        let (dx, dy) = ((rim[0] - center[0]) / length, (rim[1] - center[1]) / length);
        let at = |reach: f64| [center[0] + dx * reach, center[1] + dy * reach];
        let mut reach = projected_length(meters, latitude_from_mercator_y(center[1]));
        for _ in 0..4 {
            let [from, to] = [center, at(reach)].map(mercator_to_lon_lat);
            let measured = turf::distance(from, to);
            if measured > 0.0 {
                reach *= meters / measured;
            }
        }
        at(reach)
    }

    fn with_range_at(&self, band: usize, at: P) -> Option<Self> {
        let [center, at] = [self.points[0], at].map(mercator_to_lon_lat);
        let meters = turf::distance(center, at);
        if !meters.is_finite() || meters <= 0.0 {
            return None;
        }
        let (near, far) = self.ranges();
        let gap = far * BAND_SEPARATION;
        let (near, far) = match band {
            0 => (meters.max(gap).min((far - gap).max(gap)), far),
            _ => (near, meters.max(near + gap)),
        };
        Some(Self {
            points: vec![self.points[0], self.at_range(near), self.at_range(far)],
            ..self.clone()
        })
    }
}
