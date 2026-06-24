use crate::dispatcher::DispatcherHandle;
use crate::milsymbol::MilSymbolBuilderState;
use crate::{
    felrax_message::{Dot, Feature, MilSymbol, Point, feature::Geom},
    map::controller::FeatureInput,
};
use egui::Color32;
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};
use galileo_types::cartesian::CartesianPoint2d as _;
use parking_lot::RwLock;
use short_uuid::short;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkerMode {
    #[default]
    None,
    Dot,
    Text,
    MilSymbol,
}

impl MarkerMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            MarkerMode::None => "none",
            MarkerMode::Dot => "dot",
            MarkerMode::Text => "text",
            MarkerMode::MilSymbol => "mil_symbol",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MarkerStyle {
    pub color: Color32,
    pub size: f32,
}

impl Default for MarkerStyle {
    fn default() -> Self {
        Self {
            color: Color32::BLACK,
            size: 8.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MarkerMeta {
    pub mode: MarkerMode,
    pub sidc: Option<String>,
    pub style: MarkerStyle,
    pub milsymbol_builder: Option<MilSymbolBuilderState>,
}

impl Default for MarkerMeta {
    fn default() -> Self {
        Self {
            mode: MarkerMode::None,
            sidc: None,
            style: MarkerStyle::default(),
            milsymbol_builder: None,
        }
    }
}

impl MarkerMeta {
    pub fn cancel(&mut self) {
        self.mode = MarkerMode::None;
    }

    pub fn select_dot(&mut self) {
        self.mode = MarkerMode::Dot;
    }

    pub fn select_text(&mut self) {
        self.mode = MarkerMode::Text;
    }

    pub fn select_mil_symbol(&mut self) {
        self.mode = MarkerMode::MilSymbol;

        if self.milsymbol_builder.is_none() {
            self.milsymbol_builder = Some(MilSymbolBuilderState::default());
        }

        if self.sidc.is_none() {
            let state = self.milsymbol_builder.clone().unwrap_or_default();
            self.sidc = Some(state.to_sidc());
        }
    }

    pub fn set_sidc(&mut self, sidc: String) {
        self.mode = MarkerMode::MilSymbol;
        self.sidc = Some(sidc);
    }
}

pub type MarkerStateHandle = Arc<RwLock<MarkerMeta>>;

pub struct MarkerHandler {
    dispatcher: DispatcherHandle,
    marker_meta: MarkerStateHandle,
}

impl MarkerHandler {
    pub fn new(dispatcher: DispatcherHandle, marker_meta: MarkerStateHandle) -> Self {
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

        let (mode, sidc, _style) = {
            let meta = self.marker_meta.read();

            if meta.mode == MarkerMode::None {
                return EventPropagation::Propagate;
            }

            (meta.mode, meta.sidc.clone(), meta.style.clone())
        };

        let Some(position) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let feature = match mode {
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
                let Some(sidc) = sidc else {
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

        self.dispatcher
            .dispatch_feature(FeatureInput::Add { feature });

        self.marker_meta.write().cancel();

        EventPropagation::Stop
    }
}

pub fn create_marker_handler(
    dispatcher: DispatcherHandle,
    marker_meta: MarkerStateHandle,
) -> MarkerHandler {
    MarkerHandler::new(dispatcher, marker_meta)
}
