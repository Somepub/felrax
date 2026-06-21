use crate::{
    felrax_message::{Circle, Feature, Point, Rectangle, feature::Geom},
    map::{
        controller::InputEvent,
        dispatcher::{DispatcherEvent, MapDispatcher},
    },
};
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use parking_lot::RwLock;
use short_uuid::short;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawMode {
    None,
    Rectangle,
    Circle,
}

#[derive(Debug, Clone)]
pub struct DrawingInProgress {
    pub first_point: Option<Point2>,
}

impl DrawingInProgress {
    pub fn new() -> Self {
        Self { first_point: None }
    }

    pub fn clear(&mut self) {
        self.first_point = None;
    }
}

pub type DrawingInProgressHandle = Arc<RwLock<DrawingInProgress>>;

#[derive(Debug)]
pub struct DrawMeta {
    pub mode: DrawMode,
}

impl Default for DrawMeta {
    fn default() -> Self {
        Self {
            mode: DrawMode::None,
        }
    }
}

pub type DrawMetaHandle = Arc<RwLock<DrawMeta>>;

pub struct DrawingHandler {
    dispatcher: MapDispatcher,
    draw_meta: DrawMetaHandle,
    drawing_in_progress: DrawingInProgressHandle,
}

impl DrawingHandler {
    pub fn new(
        dispatcher: MapDispatcher,
        draw_meta: DrawMetaHandle,
        drawing_in_progress: DrawingInProgressHandle,
    ) -> Self {
        Self {
            dispatcher,
            draw_meta,
            drawing_in_progress,
        }
    }
}

impl UserEventHandler for DrawingHandler {
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let UserEvent::Click(_, click) = event else {
            return EventPropagation::Propagate;
        };

        let mode = { self.draw_meta.read().mode };

        if mode == DrawMode::None {
            return EventPropagation::Propagate;
        }

        let Some(position) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let mut drawing = self.drawing_in_progress.write();

        let Some(first_point) = drawing.first_point else {
            drawing.first_point = Some(position);

            return EventPropagation::Stop;
        };

        drawing.clear();

        drop(drawing);

        let feature = match mode {
            DrawMode::Rectangle => {
                let width = (position.x() - first_point.x()).abs();
                let height = (position.y() - first_point.y()).abs();
                let center_x = (position.x() + first_point.x()) * 0.5;
                let center_y = (position.y() + first_point.y()) * 0.5;

                Feature {
                    uid: short!().to_string(),
                    pos: Some(Point {
                        lat: center_x,
                        lon: center_y,
                    }),
                    geom: Some(Geom::Rectangle(Rectangle {
                        width_m: width,
                        height_m: height,
                    })),
                    ..Default::default()
                }
            }

            DrawMode::Circle => {
                let dx = position.x() - first_point.x();
                let dy = position.y() - first_point.y();
                let radius = (dx * dx + dy * dy).sqrt();

                Feature {
                    uid: short!().to_string(),
                    pos: Some(Point {
                        lat: first_point.x(),
                        lon: first_point.y(),
                    }),
                    geom: Some(Geom::Circle(Circle { radius_m: radius })),
                    ..Default::default()
                }
            }

            DrawMode::None => {
                return EventPropagation::Propagate;
            }
        };

        self.dispatcher
            .dispatch(DispatcherEvent::Input(InputEvent::AddFeature { feature }));

        EventPropagation::Stop
    }
}

pub fn create_draw_handler(
    dispatcher: MapDispatcher,
    draw_meta: DrawMetaHandle,
    drawing_in_progress: DrawingInProgressHandle,
) -> DrawingHandler {
    DrawingHandler::new(dispatcher, draw_meta, drawing_in_progress)
}
