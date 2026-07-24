use crate::{
    dispatcher::DispatcherHandle,
    felrax_message::{Feature, MilGraphic, Point, feature::Geom},
    map::{
        controller::{FeatureInput, InteractionInput},
        web_mercator_to_lat_lon,
    },
    milgraphics::MilGraphicBuilderState,
};
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use galileo::control::MouseButton;
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};
use galileo_types::cartesian::Point2;
use parking_lot::RwLock;
use short_uuid::short;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphicMode {
    #[default]
    None,
    Placing,
}

#[derive(Debug, Clone, Default)]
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
    dispatcher: DispatcherHandle,
    graphic_meta: GraphicMetaHandle,
}

impl MilGraphicHandler {
    pub fn new(dispatcher: DispatcherHandle, graphic_meta: GraphicMetaHandle) -> Self {
        Self {
            dispatcher,
            graphic_meta,
        }
    }
}

impl UserEventHandler for MilGraphicHandler {
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let UserEvent::Click(_button, click) = event else {
            return EventPropagation::Propagate;
        };
        #[cfg(not(any(target_os = "android", feature = "android-preview")))]
        if *_button != MouseButton::Left {
            return EventPropagation::Propagate;
        }

        {
            let meta = self.graphic_meta.read();

            if meta.mode == GraphicMode::None {
                return EventPropagation::Propagate;
            }
        }

        let Some(map_point) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let (ready, sidc, map_points) = {
            let mut meta = self.graphic_meta.write();

            meta.pending.push(map_point);

            let ready = meta.is_ready();
            let sidc = meta.state.graphic.sidc().to_string();
            let map_points = meta.pending.clone();

            if ready {
                meta.reset();

                // Keep mode active so the same tactical graphic can be placed again.
                meta.mode = GraphicMode::Placing;
            }

            (ready, sidc, map_points)
        };

        if !ready {
            self.dispatcher
                .dispatch_interaction(InteractionInput::SetDraftPoints { points: map_points });

            return EventPropagation::Stop;
        }

        self.dispatcher
            .dispatch_interaction(InteractionInput::SetDraftPoints { points: Vec::new() });

        let control_points: Vec<Point> = map_points
            .iter()
            .map(|point| {
                let (lat, lon) = web_mercator_to_lat_lon(*point);
                Point { lat, lon }
            })
            .collect();

        let Some(first_point) = control_points.first().cloned() else {
            return EventPropagation::Stop;
        };

        let feature = Feature {
            uid: short!().to_string(),
            pos: Some(first_point),
            geom: Some(Geom::Milgraphic(MilGraphic {
                sidc,
                control_points,
            })),
            ..Default::default()
        };

        self.dispatcher
            .dispatch_feature(FeatureInput::Add { feature });

        EventPropagation::Stop
    }
}

pub fn create_graphic_handler(
    dispatcher: DispatcherHandle,
    graphic_meta: GraphicMetaHandle,
) -> MilGraphicHandler {
    MilGraphicHandler::new(dispatcher, graphic_meta)
}
