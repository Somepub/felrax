//! Drawing handling for map handler.

use crate::{
    dispatcher::DispatcherHandle,
    envelope::EnvelopeBuilder,
    felrax_message::{
        Circle, Drawing as FeatureDrawing, Feature, Point, Rectangle, Rgba, Style, drawing,
        feature::Geom,
    },
    map::{
        MapSymbolSize,
        controller::{FeatureInput, InteractionInput},
        handler::double_click::DoubleClickTracker,
        web_mercator_to_lat_lon,
    },
    ui_profile::compact_ui,
};
use egui::Color32;
use galileo::control::MouseButton;
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use parking_lot::RwLock;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DrawMode {
    #[default]
    None,
    Rectangle,
    Circle,
    Ellipse,
    Shape,
    Freehand,
    Line,
}

impl DrawMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            DrawMode::None => "None",
            DrawMode::Rectangle => "Rectangle",
            DrawMode::Circle => "Circle",
            DrawMode::Line => "Line",
            DrawMode::Ellipse => "Ellipse",
            DrawMode::Shape => "Shape",
            DrawMode::Freehand => "Freehand",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DrawStyle {
    pub color: Color32,
    pub fill: bool,
    pub stroke_width: f32,
}

impl Default for DrawStyle {
    fn default() -> Self {
        Self {
            color: Color32::BLACK,
            fill: false,
            stroke_width: MapSymbolSize::FeatureStroke.points(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DrawingState {
    pub mode: DrawMode,
    pub first_point: Option<Point2>,
    pub points: Vec<Point2>,
    pub style: DrawStyle,
}

impl Default for DrawingState {
    fn default() -> Self {
        Self {
            mode: DrawMode::None,
            first_point: None,
            points: Vec::new(),
            style: DrawStyle::default(),
        }
    }
}

impl DrawingState {
    pub fn start(&mut self, mode: DrawMode) {
        self.mode = mode;
        self.first_point = None;
        self.points.clear();
    }

    pub fn cancel(&mut self) {
        self.mode = DrawMode::None;
        self.first_point = None;
        self.points.clear();
    }

    pub fn clear_progress(&mut self) {
        self.first_point = None;
        self.points.clear();
    }

    pub fn is_active(&self) -> bool {
        self.mode != DrawMode::None
    }
}

pub type DrawingStateHandle = Arc<RwLock<DrawingState>>;

pub struct DrawingHandler {
    dispatcher: DispatcherHandle,
    drawing: DrawingStateHandle,
    double_click: DoubleClickTracker,
}

impl DrawingHandler {
    pub fn new(dispatcher: DispatcherHandle, drawing: DrawingStateHandle) -> Self {
        Self {
            dispatcher,
            drawing,
            double_click: DoubleClickTracker::default(),
        }
    }
}

impl UserEventHandler for DrawingHandler {
    fn cancel_drag(&self) {
        let mut drawing = self.drawing.write();
        if drawing.mode == DrawMode::Freehand && !drawing.points.is_empty() {
            drawing.clear_progress();
            drop(drawing);
            self.dispatch_clear_draft();
        }
    }

    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let finishes_placement = self.double_click.finishes_placement(event);
        let mode = self.drawing.read().mode;
        if mode == DrawMode::None {
            return EventPropagation::Propagate;
        }

        if let UserEvent::DoubleClick(_, _) = event
            && mode == DrawMode::Shape
        {
            if finishes_placement {
                let dropped = self.drop_second_tap();
                if !finish_drawing_placement(&self.dispatcher, &self.drawing) && dropped {
                    self.dispatch_shape_draft();
                }
            }
            return EventPropagation::Stop;
        }

        if let UserEvent::PointerMoved(pointer) = event {
            self.handle_cursor_preview(pointer.screen_pointer_position, map, mode);
            return EventPropagation::Propagate;
        }

        if mode == DrawMode::Freehand {
            return self.handle_freehand(event, map);
        }

        let UserEvent::Click(button, click) = event else {
            return EventPropagation::Propagate;
        };

        if !accept_drawing_button(*button) {
            return EventPropagation::Propagate;
        }

        let Some(map_point) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        if mode == DrawMode::Shape {
            {
                let mut drawing = self.drawing.write();
                if drawing.mode != DrawMode::Shape {
                    return EventPropagation::Propagate;
                }
                let placed = drawing.points.len();
                push_distinct_point(&mut drawing.points, map_point);
                if drawing.points.len() > placed {
                    self.double_click.point_added();
                }
                drawing.first_point = drawing.points.first().copied();
            }
            self.dispatch_shape_draft();
            return EventPropagation::Stop;
        }

        let first_point_and_style = {
            let mut drawing = self.drawing.write();

            if drawing.mode != mode || drawing.mode == DrawMode::None || mode == DrawMode::Freehand
            {
                return EventPropagation::Propagate;
            }

            if let Some(first_point) = drawing.first_point {
                let style = drawing.style;
                Some((first_point, style))
            } else {
                drawing.first_point = Some(map_point);
                None
            }
        };

        let Some((first_point, style)) = first_point_and_style else {
            self.dispatch_draft_points(vec![map_point], false);
            return EventPropagation::Stop;
        };
        self.dispatch_clear_draft();
        let Some(feature) = self.two_point_feature(mode, first_point, map_point, style) else {
            return EventPropagation::Stop;
        };

        self.drawing.write().cancel();
        self.dispatch_clear_draft();
        self.dispatcher
            .dispatch_feature(FeatureInput::Add { feature });

        EventPropagation::Stop
    }
}

impl DrawingHandler {
    fn drop_second_tap(&self) -> bool {
        let mut drawing = self.drawing.write();
        let repeated = self.double_click.by_touch()
            && self.double_click.added_point()
            && drawing.points.len() >= 2;
        if repeated {
            drawing.points.pop();
        }
        repeated
    }

    fn dispatch_shape_draft(&self) {
        let (points, style) = {
            let drawing = self.drawing.read();
            (drawing.points.clone(), drawing.style)
        };
        self.dispatch_draft_points(points.clone(), false);
        self.dispatch_draft_preview(shape_preview_feature(&points, style));
    }

    fn handle_cursor_preview(&self, screen_position: Point2, map: &mut Map, mode: DrawMode) {
        let (first_point, points, style) = {
            let state = self.drawing.read();
            if state.mode != mode {
                return;
            }
            let has_anchor = if mode == DrawMode::Shape {
                !state.points.is_empty()
            } else {
                state.first_point.is_some()
            };
            if !has_anchor {
                return;
            }
            (state.first_point, state.points.clone(), state.style)
        };
        let Some(cursor) = map.view().screen_to_map(screen_position) else {
            return;
        };

        let feature = match mode {
            DrawMode::Rectangle | DrawMode::Circle | DrawMode::Ellipse | DrawMode::Line => {
                first_point.and_then(|first| self.two_point_feature(mode, first, cursor, style))
            }
            DrawMode::Shape if !points.is_empty() => {
                let mut preview_points = points;
                push_distinct_point(&mut preview_points, cursor);
                shape_preview_feature(&preview_points, style)
            }
            _ => None,
        };
        self.dispatch_draft_preview(feature);
    }

    fn two_point_feature(
        &self,
        mode: DrawMode,
        first_point: Point2,
        map_point: Point2,
        style: DrawStyle,
    ) -> Option<Feature> {
        match mode {
            DrawMode::Rectangle => {
                let width = (map_point.x() - first_point.x()).abs();
                let height = (map_point.y() - first_point.y()).abs();
                let center = Point2::new(
                    (map_point.x() + first_point.x()) * 0.5,
                    (map_point.y() + first_point.y()) * 0.5,
                );
                let (lat, lon) = web_mercator_to_lat_lon(center);
                Some(EnvelopeBuilder::feature_build(
                    (lat, lon),
                    Geom::Rectangle(Rectangle {
                        width_m: width,
                        height_m: height,
                    }),
                    Some(draw_style(style)),
                ))
            }
            DrawMode::Circle => {
                let dx = map_point.x() - first_point.x();
                let dy = map_point.y() - first_point.y();
                let radius = (dx * dx + dy * dy).sqrt();
                let (lat, lon) = web_mercator_to_lat_lon(first_point);
                Some(EnvelopeBuilder::feature_build(
                    (lat, lon),
                    Geom::Circle(Circle { radius_m: radius }),
                    Some(draw_style(style)),
                ))
            }
            DrawMode::Ellipse => {
                let width_m = (map_point.x() - first_point.x()).abs();
                let height_m = (map_point.y() - first_point.y()).abs();
                let center = Point2::new(
                    (map_point.x() + first_point.x()) * 0.5,
                    (map_point.y() + first_point.y()) * 0.5,
                );
                let (lat, lon) = web_mercator_to_lat_lon(center);
                Some(EnvelopeBuilder::feature_build(
                    (lat, lon),
                    Geom::Drawing(FeatureDrawing {
                        kind: drawing::Kind::Ellipse as i32,
                        width_m,
                        height_m,
                        rotation_degrees: 0.0,
                        points: Vec::new(),
                    }),
                    Some(draw_style(style)),
                ))
            }
            DrawMode::Line => {
                Some(self.path_feature(drawing::Kind::Line, vec![first_point, map_point], style))
            }
            DrawMode::None | DrawMode::Shape | DrawMode::Freehand => None,
        }
    }

    fn handle_freehand(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        match event {
            UserEvent::DragStarted(button, pointer) if freehand_button(*button) => {
                let Some(point) = map.view().screen_to_map(pointer.screen_pointer_position) else {
                    return EventPropagation::Stop;
                };
                self.drawing.write().points = vec![point];
                self.dispatch_draft_points(vec![point], true);
                EventPropagation::Consume
            }
            UserEvent::Drag(button, _, pointer) if freehand_button(*button) => {
                let Some(point) = map.view().screen_to_map(pointer.screen_pointer_position) else {
                    return EventPropagation::Consume;
                };
                let points = {
                    let mut drawing = self.drawing.write();
                    push_distinct_point(&mut drawing.points, point);
                    drawing.points.clone()
                };
                self.dispatch_draft_points(points, true);
                EventPropagation::Consume
            }
            UserEvent::DragEnded(button, pointer) if freehand_button(*button) => {
                let Some(point) = map.view().screen_to_map(pointer.screen_pointer_position) else {
                    self.drawing.write().points.clear();
                    self.dispatch_clear_draft();
                    return EventPropagation::Consume;
                };
                let (points, style) = {
                    let mut drawing = self.drawing.write();
                    push_distinct_point(&mut drawing.points, point);
                    (std::mem::take(&mut drawing.points), drawing.style)
                };
                if points.len() >= 2 {
                    let feature = self.path_feature(drawing::Kind::Freehand, points, style);
                    self.drawing.write().cancel();
                    self.dispatch_clear_draft();
                    self.dispatcher
                        .dispatch_feature(FeatureInput::Add { feature });
                } else {
                    self.dispatch_clear_draft();
                }
                EventPropagation::Consume
            }
            UserEvent::Click(button, _) if freehand_button(*button) => EventPropagation::Stop,
            _ => EventPropagation::Propagate,
        }
    }

    fn path_feature(&self, kind: drawing::Kind, points: Vec<Point2>, style: DrawStyle) -> Feature {
        path_feature(kind, points, style)
    }

    fn dispatch_draft_points(&self, points: Vec<Point2>, connect_draft_points: bool) {
        self.dispatcher
            .dispatch_interaction(InteractionInput::SetDraftPoints {
                points,
                connect_draft_points,
                graphic: None,
            });
    }

    fn dispatch_draft_preview(&self, feature: Option<Feature>) {
        self.dispatcher
            .dispatch_interaction(InteractionInput::SetDraftPreview { feature });
    }

    fn dispatch_clear_draft(&self) {
        self.dispatcher
            .dispatch_interaction(InteractionInput::ClearDraftPoints);
    }
}

fn freehand_button(button: MouseButton) -> bool {
    // Galileo reports direct touch as Other, regardless of the UI layout.
    matches!(button, MouseButton::Left | MouseButton::Other)
}

pub(crate) fn accept_drawing_button(button: MouseButton) -> bool {
    compact_ui() || button == MouseButton::Left
}

pub(crate) fn push_distinct_point(points: &mut Vec<Point2>, point: Point2) {
    let should_add = points
        .last()
        .is_none_or(|last| (point.x() - last.x()).hypot(point.y() - last.y()) >= 2.0);
    if should_add {
        points.push(point);
    }
}

fn shape_preview_feature(points: &[Point2], style: DrawStyle) -> Option<Feature> {
    if points.len() < 2 {
        return None;
    }
    let kind = if points.len() >= 3 {
        drawing::Kind::Shape
    } else {
        drawing::Kind::Line
    };
    Some(path_feature(kind, points.to_vec(), style))
}

fn path_feature(kind: drawing::Kind, points: Vec<Point2>, style: DrawStyle) -> Feature {
    let geographic_points = points
        .iter()
        .map(|point| {
            let (lat, lon) = web_mercator_to_lat_lon(*point);
            Point { lat, lon }
        })
        .collect::<Vec<_>>();
    let center = points.iter().fold(Point2::new(0.0, 0.0), |center, point| {
        Point2::new(center.x() + point.x(), center.y() + point.y())
    });
    let center = Point2::new(
        center.x() / points.len() as f64,
        center.y() / points.len() as f64,
    );
    let (lat, lon) = web_mercator_to_lat_lon(center);
    EnvelopeBuilder::feature_build(
        (lat, lon),
        Geom::Drawing(FeatureDrawing {
            kind: kind as i32,
            width_m: 0.0,
            height_m: 0.0,
            rotation_degrees: 0.0,
            points: geographic_points,
        }),
        Some(draw_style(style)),
    )
}

pub fn finish_drawing_placement(
    dispatcher: &DispatcherHandle,
    drawing: &DrawingStateHandle,
) -> bool {
    let (points, style) = {
        let mut state = drawing.write();
        if state.mode != DrawMode::Shape || state.points.len() < 3 {
            return false;
        }
        let points = std::mem::take(&mut state.points);
        state.cancel();
        (points, state.style)
    };
    dispatcher.dispatch_interaction(InteractionInput::ClearDraftPoints);
    let geographic_points = points
        .iter()
        .map(|point| {
            let (lat, lon) = web_mercator_to_lat_lon(*point);
            Point { lat, lon }
        })
        .collect::<Vec<_>>();
    let center = points.iter().fold(Point2::new(0.0, 0.0), |center, point| {
        Point2::new(center.x() + point.x(), center.y() + point.y())
    });
    let center = Point2::new(
        center.x() / points.len() as f64,
        center.y() / points.len() as f64,
    );
    let (lat, lon) = web_mercator_to_lat_lon(center);
    let feature = EnvelopeBuilder::feature_build(
        (lat, lon),
        Geom::Drawing(FeatureDrawing {
            kind: drawing::Kind::Shape as i32,
            width_m: 0.0,
            height_m: 0.0,
            rotation_degrees: 0.0,
            points: geographic_points,
        }),
        Some(draw_style(style)),
    );
    dispatcher.dispatch_feature(FeatureInput::Add { feature });
    true
}

fn draw_style(style: DrawStyle) -> Style {
    Style {
        rgba: Some(color_to_rgba(style.color)),
        stroke: style.stroke_width,
        size: 1.0,
        fill: style.fill,
        fill_rgba: Some(fill_rgba(style.color)),
        ..Default::default()
    }
}

fn color_to_rgba(color: Color32) -> Rgba {
    Rgba {
        r: color.r().into(),
        g: color.g().into(),
        b: color.b().into(),
        a: color.a().into(),
    }
}

fn fill_rgba(color: Color32) -> Rgba {
    Rgba {
        r: color.r().into(),
        g: color.g().into(),
        b: color.b().into(),
        a: 40,
    }
}

pub fn create_draw_handler(
    dispatcher: DispatcherHandle,
    drawing: DrawingStateHandle,
) -> DrawingHandler {
    DrawingHandler::new(dispatcher, drawing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dispatcher::DispatcherEvent, map::InputEvent};
    use galileo::control::{EventProcessor, RawUserEvent, TouchEvent};
    use galileo_types::cartesian::Size;

    fn setup() -> (
        EventProcessor,
        Map,
        DrawingStateHandle,
        crossbeam_channel::Receiver<DispatcherEvent>,
    ) {
        let (dispatcher, events) = DispatcherHandle::recording();
        let drawing = DrawingStateHandle::default();
        drawing.write().start(DrawMode::Freehand);
        let mut processor = EventProcessor::default();
        processor.add_handler(create_draw_handler(dispatcher, drawing.clone()));
        let mut map = galileo::MapBuilder::default()
            .with_latlon(59.4, 24.7)
            .with_resolution(1.0)
            .build();
        map.set_size(Size::new(400.0, 800.0));
        processor.add_handler(galileo::control::MapController::default());
        (processor, map, drawing, events)
    }

    fn touch(x: f64, y: f64) -> TouchEvent {
        TouchEvent {
            touch_id: 1,
            position: Point2::new(x, y),
        }
    }

    fn drag(processor: &mut EventProcessor, map: &mut Map) {
        for event in [
            RawUserEvent::TouchStart(touch(40.0, 60.0)),
            RawUserEvent::TouchMove(touch(41.0, 60.0)),
            RawUserEvent::TouchMove(touch(80.0, 85.0)),
        ] {
            processor.handle(event, map);
        }
        assert!(processor.is_dragging());
    }

    #[test]
    fn cancelled_stroke_is_discarded_and_next_drag_works() {
        let (mut processor, mut map, drawing, events) = setup();
        drag(&mut processor, &mut map);
        processor.cancel_input();
        processor.handle(RawUserEvent::TouchEnd(touch(110.0, 60.0)), &mut map);
        assert!(drawing.read().points.is_empty());
        assert_eq!(drawing.read().mode, DrawMode::Freehand);
        assert!(!processor.is_dragging() && !processor.has_active_touches());
        assert!(
            !events
                .try_iter()
                .any(|e| matches!(e, DispatcherEvent::Input(InputEvent::Feature(_))))
        );
        drag(&mut processor, &mut map);
        processor.handle(RawUserEvent::TouchEnd(touch(110.0, 60.0)), &mut map);
        assert!(!drawing.read().is_active());
    }

    #[test]
    fn pinch_cancels_the_stroke_and_zooms_without_saving() {
        let (mut processor, mut map, drawing, events) = setup();
        drag(&mut processor, &mut map);
        let second = |x| TouchEvent {
            touch_id: 2,
            position: Point2::new(x, 85.0),
        };
        let resolution = map.view().resolution();
        for event in [
            RawUserEvent::TouchStart(second(180.0)),
            RawUserEvent::TouchMove(second(180.0)),
            RawUserEvent::TouchMove(second(230.0)),
            RawUserEvent::TouchEnd(second(230.0)),
            RawUserEvent::TouchMove(touch(81.0, 85.0)),
            RawUserEvent::TouchEnd(touch(81.0, 85.0)),
        ] {
            processor.handle(event, &mut map);
        }
        assert!(map.view().resolution() < resolution);
        assert!(drawing.read().points.is_empty());
        assert_eq!(drawing.read().mode, DrawMode::Freehand);
        assert!(
            !events
                .try_iter()
                .any(|e| matches!(e, DispatcherEvent::Input(InputEvent::Feature(_))))
        );
    }

    #[test]
    fn lifting_finger_commits_one_freehand_stroke() {
        let (mut processor, mut map, drawing, events) = setup();
        let center = map.view().projected_position();
        drag(&mut processor, &mut map);
        assert_eq!(drawing.read().points.len(), 2);
        processor.handle(RawUserEvent::TouchEnd(touch(110.0, 60.0)), &mut map);
        assert!(!processor.is_dragging());
        assert!(!drawing.read().is_active());
        let mut added = events.try_iter().filter_map(|event| match event {
            DispatcherEvent::Input(InputEvent::Feature(FeatureInput::Add { feature })) => {
                Some(feature)
            }
            _ => None,
        });
        let Some(Geom::Drawing(stroke)) = added.next().unwrap().geom else {
            panic!("expected a drawing");
        };
        assert_eq!(stroke.kind, drawing::Kind::Freehand as i32);
        assert_eq!(stroke.points.len(), 3);
        assert!(added.next().is_none());
        assert_eq!(map.view().projected_position(), center);
        drag(&mut processor, &mut map);
        processor.handle(RawUserEvent::TouchEnd(touch(110.0, 60.0)), &mut map);
        assert_ne!(map.view().projected_position(), center);
        assert!(!processor.is_dragging());
        assert!(added.next().is_none());
    }

    #[test]
    fn double_tap_finishes_a_shape_without_a_stray_corner() {
        let (mut processor, mut map, drawing, events) = setup();
        drawing.write().start(DrawMode::Shape);
        let mut tap = |x, y| {
            for event in [
                RawUserEvent::TouchStart(touch(x, y)),
                RawUserEvent::TouchEnd(touch(x, y)),
            ] {
                processor.handle(event, &mut map);
            }
        };

        tap(50.0, 50.0);
        tap(300.0, 60.0);
        tap(330.0, 60.0);
        assert!(drawing.read().is_active());
        assert_eq!(drawing.read().points.len(), 2);

        tap(320.0, 400.0);
        assert!(drawing.read().is_active());
        tap(320.0, 430.0);
        assert!(!drawing.read().is_active());
        let corners: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                DispatcherEvent::Input(InputEvent::Feature(FeatureInput::Add { feature })) => {
                    match feature.geom {
                        Some(Geom::Drawing(shape)) => Some(shape.points.len()),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect();
        assert_eq!(corners, [3]);
    }

    #[test]
    fn only_a_double_click_in_one_place_finishes_a_shape() {
        let (mut processor, mut map, drawing, _events) = setup();
        drawing.write().start(DrawMode::Shape);
        let mut quick_click = |x, y| {
            for event in [
                RawUserEvent::PointerMoved(Point2::new(x, y)),
                RawUserEvent::ButtonPressed(MouseButton::Left),
                RawUserEvent::ButtonReleased(MouseButton::Left),
            ] {
                processor.handle(event, &mut map);
            }
        };

        for (x, y) in [(50.0, 50.0), (300.0, 60.0), (320.0, 400.0), (60.0, 420.0)] {
            quick_click(x, y);
        }
        assert!(drawing.read().is_active());
        assert_eq!(drawing.read().points.len(), 4);

        quick_click(60.0, 420.0);
        assert!(!drawing.read().is_active());
    }
}
