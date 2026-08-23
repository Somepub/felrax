use crate::{
    dispatcher::DispatcherHandle,
    envelope::random_object_id,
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

    pub fn can_finish(&self) -> bool {
        self.pending.len() >= self.state.graphic.min_points()
    }

    fn accepts_more_points(&self) -> bool {
        self.state
            .graphic
            .placement()
            .accepts_more_points(self.pending.len())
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
        if matches!(event, UserEvent::DoubleClick(_, _)) {
            let active_variable_graphic = {
                let meta = self.graphic_meta.read();
                meta.mode != GraphicMode::None
                    && meta.state.graphic.placement().max_points.is_none()
            };
            if active_variable_graphic {
                finish_graphic_placement(&self.dispatcher, &self.graphic_meta);
                return EventPropagation::Stop;
            }
        }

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

        let auto_finish = {
            let mut meta = self.graphic_meta.write();

            if !meta.accepts_more_points() {
                return EventPropagation::Stop;
            }
            meta.pending.push(map_point);
            let map_points = meta.pending.clone();
            let graphic_sidc = meta.state.graphic.sidc().to_owned();
            let graphic_label = meta.state.label.clone();
            let graphic_stroke = meta.state.stroke.clone();
            let graphic_fill = meta.state.fill.clone();
            let graphic_stroke_width = meta.state.stroke_width;
            let auto_finish = meta
                .state
                .graphic
                .placement()
                .completes_automatically(meta.pending.len());
            drop(meta);
            self.dispatcher
                .dispatch_interaction(InteractionInput::SetDraftPoints {
                    points: map_points,
                    graphic_sidc: Some(graphic_sidc),
                    graphic_label: Some(graphic_label),
                    graphic_stroke: Some(graphic_stroke),
                    graphic_fill: if graphic_fill.is_empty() {
                        None
                    } else {
                        Some(graphic_fill)
                    },
                    graphic_stroke_width: Some(graphic_stroke_width),
                });
            auto_finish
        };

        if auto_finish {
            finish_graphic_placement(&self.dispatcher, &self.graphic_meta);
        }

        EventPropagation::Stop
    }
}

pub fn finish_graphic_placement(
    dispatcher: &DispatcherHandle,
    graphic_meta: &GraphicMetaHandle,
) -> bool {
    let (sidc, map_points) = {
        let mut meta = graphic_meta.write();
        if meta.mode == GraphicMode::None || !meta.can_finish() {
            return false;
        }
        let result = (
            meta.state.graphic.sidc().to_owned(),
            std::mem::take(&mut meta.pending),
        );
        meta.mode = GraphicMode::Placing;
        result
    };

    dispatcher.dispatch_interaction(InteractionInput::ClearDraftPoints);
    let control_points = map_points
        .iter()
        .map(|point| {
            let (lat, lon) = web_mercator_to_lat_lon(*point);
            Point { lat, lon }
        })
        .collect::<Vec<_>>();
    let Some(first_point) = control_points.first().cloned() else {
        return false;
    };
    dispatcher.dispatch_feature(FeatureInput::Add {
        feature: Feature {
            uid: random_object_id(),
            pos: Some(first_point),
            geom: Some(Geom::Milgraphic(MilGraphic {
                sidc,
                control_points,
            })),
            ..Default::default()
        },
    });
    true
}

pub fn create_graphic_handler(
    dispatcher: DispatcherHandle,
    graphic_meta: GraphicMetaHandle,
) -> MilGraphicHandler {
    MilGraphicHandler::new(dispatcher, graphic_meta)
}
