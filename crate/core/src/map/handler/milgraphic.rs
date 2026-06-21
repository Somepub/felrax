use crate::{
    felrax_message::{Feature, MilGraphic, Point, feature::Geom},
    map::{
        controller::InputEvent,
        dispatcher::{DispatcherEvent, MapDispatcher},
    },
    milgraphics::MilGraphicBuilderState,
};
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use parking_lot::RwLock;
use short_uuid::short;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphicMode {
    #[default]
    None,
    Placing,
}

pub struct GraphicMeta {
    pub mode: GraphicMode,
    pub state: MilGraphicBuilderState,
    pub pending: Vec<Point2>,
}

pub type GraphicMetaHandle = Arc<RwLock<GraphicMeta>>;

impl GraphicMeta {
    pub fn new() -> Self {
        Self {
            mode: GraphicMode::None,
            state: MilGraphicBuilderState::default(),
            pending: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.pending.clear();
    }

    fn is_ready(&self) -> bool {
        self.pending.len() >= self.state.graphic.min_points()
    }
}

pub struct MilGraphicHandler {
    dispatcher: MapDispatcher,
    graphic_meta: GraphicMetaHandle,
}

impl MilGraphicHandler {
    pub fn new(dispatcher: MapDispatcher, graphic_meta: GraphicMetaHandle) -> Self {
        Self {
            dispatcher,
            graphic_meta,
        }
    }
}

impl UserEventHandler for MilGraphicHandler {
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let UserEvent::Click(_, click) = event else {
            return EventPropagation::Propagate;
        };

        {
            let meta = self.graphic_meta.read();
            if meta.mode == GraphicMode::None {
                return EventPropagation::Propagate;
            }
        }

        let Some(map_pos) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let mut meta = self.graphic_meta.write();
        meta.pending.push(map_pos);

        if !meta.is_ready() {
            return EventPropagation::Stop;
        }

        let sidc = meta.state.graphic.sidc().to_string();
        let points = meta.pending.clone();

        meta.reset();
        meta.mode = GraphicMode::None;

        drop(meta);

        let feature = Feature {
            uid: short!().to_string(),
            pos: Some(Point {
                lat: points[0].x(),
                lon: points[0].y(),
            }),
            geom: Some(Geom::Milgraphic(MilGraphic {
                sidc,
                control_points: points
                    .iter()
                    .map(|p| Point {
                        lat: p.x(),
                        lon: p.y(),
                    })
                    .collect(),
            })),
            ..Default::default()
        };

        self.dispatcher
            .dispatch(DispatcherEvent::Input(InputEvent::AddFeature { feature }));

        EventPropagation::Stop
    }
}

pub fn create_graphic_handler(
    dispatcher: MapDispatcher,
    graphic_meta: GraphicMetaHandle,
) -> MilGraphicHandler {
    MilGraphicHandler::new(dispatcher, graphic_meta)
}
