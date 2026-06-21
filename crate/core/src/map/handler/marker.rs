use std::sync::Arc;

use crate::{
    felrax_message::{Dot, Feature, MilSymbol, Point, feature::Geom},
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
use parking_lot::RwLock;
use short_uuid::short;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkerMode {
    #[default]
    None,
    Dot,
    Text,
    MilSymbol,
}

pub struct MarkerMeta {
    pub mode: MarkerMode,
    pub sidc: Option<String>,
}

impl Default for MarkerMeta {
    fn default() -> Self {
        Self {
            mode: MarkerMode::None,
            sidc: None,
        }
    }
}

pub type MarkerMetaHandle = Arc<RwLock<MarkerMeta>>;

pub struct MarkerHandler {
    dispatcher: MapDispatcher,
    marker_meta: MarkerMetaHandle,
}

impl MarkerHandler {
    pub fn new(dispatcher: MapDispatcher, marker_meta: MarkerMetaHandle) -> Self {
        Self {
            dispatcher,
            marker_meta,
        }
    }
}

impl UserEventHandler for MarkerHandler {
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let UserEvent::Click(_, click) = event else {
            return EventPropagation::Propagate;
        };

        let meta = self.marker_meta.read();

        if meta.mode == MarkerMode::None {
            return EventPropagation::Propagate;
        }

        let Some(position) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let feature = match meta.mode {
            MarkerMode::Dot => Feature {
                uid: short!().to_string(),

                pos: Some(Point {
                    lat: position.x(),
                    lon: position.y(),
                }),

                geom: Some(Geom::Dot(Dot::default())),

                ..Default::default()
            },

            MarkerMode::MilSymbol => {
                let Some(sidc) = meta.sidc.clone() else {
                    return EventPropagation::Stop;
                };

                Feature {
                    uid: short!().to_string(),

                    pos: Some(Point {
                        lat: position.x(),
                        lon: position.y(),
                    }),

                    geom: Some(Geom::Milsymbol(MilSymbol { sidc })),

                    ..Default::default()
                }
            }

            MarkerMode::Text => {
                return EventPropagation::Stop;
            }

            MarkerMode::None => {
                return EventPropagation::Propagate;
            }
        };

        drop(meta);

        self.dispatcher
            .dispatch(DispatcherEvent::Input(InputEvent::AddFeature { feature }));

        self.marker_meta.write().mode = MarkerMode::None;

        EventPropagation::Stop
    }
}

pub fn create_marker_handler(
    dispatcher: MapDispatcher,
    marker_meta: MarkerMetaHandle,
) -> MarkerHandler {
    MarkerHandler::new(dispatcher, marker_meta)
}
