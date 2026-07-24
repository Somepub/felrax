use crate::dispatcher::DispatcherHandle;
use crate::envelope::EnvelopeBuilder;
use crate::map::web_mercator_to_lat_lon;
use crate::milsymbol::MilSymbolBuilderState;
use crate::{
    felrax_message::{Dot, MilSymbol, Rgba, Style, feature::Geom},
    map::{MapSymbolSize, controller::FeatureInput},
};
use egui::Color32;
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use galileo::control::MouseButton;
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};
use parking_lot::RwLock;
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
}

impl Default for MarkerStyle {
    fn default() -> Self {
        Self {
            color: Color32::BLACK,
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
        let UserEvent::Click(_button, click) = event else {
            return EventPropagation::Propagate;
        };
        #[cfg(not(any(target_os = "android", feature = "android-preview")))]
        if *_button != MouseButton::Left {
            return EventPropagation::Propagate;
        }

        let (mode, sidc, style, milsymbol_builder) = {
            let meta = self.marker_meta.read();

            if meta.mode == MarkerMode::None {
                return EventPropagation::Propagate;
            }

            (
                meta.mode,
                meta.sidc.clone(),
                meta.style.clone(),
                meta.milsymbol_builder.clone(),
            )
        };

        let Some(position) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let (lat, lon) = web_mercator_to_lat_lon(position);

        let feature = match mode {
            MarkerMode::Dot => {
                let geom = Geom::Dot(Dot::default());

                EnvelopeBuilder::feature_build((lat, lon), geom, Some(dot_style(style.color)))
            }

            MarkerMode::MilSymbol => {
                let builder = milsymbol_builder.unwrap_or_default();

                EnvelopeBuilder::feature_build(
                    (lat, lon),
                    Geom::Milsymbol(MilSymbol {
                        sidc: sidc.unwrap_or_default(),
                        text_fields: builder.text.to_map(),
                        standard: builder.standard.wire_value(),
                    }),
                    None,
                )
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

        EventPropagation::Stop
    }
}

fn dot_style(color: Color32) -> Style {
    Style {
        rgba: Some(color_to_rgba(color)),
        stroke: 2.0,
        size: MapSymbolSize::FeatureDot.points(),
        fill: false,
        fill_rgba: None,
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

pub fn create_marker_handler(
    dispatcher: DispatcherHandle,
    marker_meta: MarkerStateHandle,
) -> MarkerHandler {
    MarkerHandler::new(dispatcher, marker_meta)
}
