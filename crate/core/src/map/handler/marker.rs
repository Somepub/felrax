use crate::{
    felrax_message::{Dot, Feature, Point, feature::Geom},
    map::{
        controller::InputEvent,
        dispatcher::{DispatcherEvent, MapDispatcher},
    },
};
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};
use galileo_types::cartesian::CartesianPoint2d as _;
use short_uuid::short;

pub struct MarkerHandler {
    dispatcher: MapDispatcher,
}

impl MarkerHandler {
    pub fn new(dispatcher: MapDispatcher) -> Self {
        Self { dispatcher }
    }
}

impl UserEventHandler for MarkerHandler {
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let UserEvent::Click(_, click) = event else {
            return EventPropagation::Propagate;
        };

        let Some(position) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let feature = Feature {
            uid: short!().to_string(),
            pos: Some(Point {
                lat: position.x(),
                lon: position.y(),
            }),
            geom: Some(Geom::Dot(Dot::default())),
            ..Default::default()
        };

        self.dispatcher
            .dispatch(DispatcherEvent::Input(InputEvent::AddFeature { feature }));

        EventPropagation::Stop
    }
}

pub fn create_marker_handler(dispatcher: MapDispatcher) -> MarkerHandler {
    MarkerHandler::new(dispatcher)
}
