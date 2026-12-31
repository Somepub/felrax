//! Marker handling for map handler.

use crate::dispatcher::DispatcherHandle;
use crate::envelope::EnvelopeBuilder;
use crate::map::renderer::{VehicleModelCategory, VehicleModelIdentity};
use crate::map::web_mercator_to_lat_lon;
use crate::milsymbol::{ControlPoint, MilSymbolBuilderState, MilSymbolTextState};
use crate::{
    felrax_message::{
        Dot, ImageFeature, MilSymbol, PhosphorIcon, Rgba, Style, Text, feature::Geom,
    },
    map::{MapSymbolSize, controller::FeatureInput},
    ui_profile::compact_ui,
};
use egui::Color32;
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
    PhosphorIcon,
    VehicleModel,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MarkerLabelSize {
    Tiny,
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
    Huge,
}

impl MarkerLabelSize {
    pub const ALL: [Self; 6] = [
        Self::Tiny,
        Self::Small,
        Self::Medium,
        Self::Large,
        Self::ExtraLarge,
        Self::Huge,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Tiny => "Tiny",
            Self::Small => "Small",
            Self::Medium => "Medium",
            Self::Large => "Large",
            Self::ExtraLarge => "Very large",
            Self::Huge => "Huge",
        }
    }

    pub fn points(self) -> f32 {
        match self {
            Self::Tiny => MapSymbolSize::FeatureLabelTiny.points(),
            Self::Small => MapSymbolSize::FeatureLabelSmall.points(),
            Self::Medium => MapSymbolSize::FeatureLabelMedium.points(),
            Self::Large => MapSymbolSize::FeatureLabelLarge.points(),
            Self::ExtraLarge => MapSymbolSize::FeatureLabelExtraLarge.points(),
            Self::Huge => MapSymbolSize::FeatureLabelHuge.points(),
        }
    }

    pub fn wire_value(self) -> u32 {
        match self {
            Self::Medium => 0,
            Self::Tiny => 1,
            Self::Small => 2,
            Self::Large => 3,
            Self::ExtraLarge => 4,
            Self::Huge => 5,
        }
    }

    pub fn from_wire_value(value: u32) -> Self {
        match value {
            1 => Self::Tiny,
            2 => Self::Small,
            3 => Self::Large,
            4 => Self::ExtraLarge,
            5 => Self::Huge,
            _ => Self::Medium,
        }
    }
}

impl MarkerMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            MarkerMode::None => "none",
            MarkerMode::Dot => "dot",
            MarkerMode::Text => "text",
            MarkerMode::MilSymbol => "mil_symbol",
            MarkerMode::PhosphorIcon => "phosphor_icon",
            MarkerMode::VehicleModel => "vehicle_model",
            MarkerMode::Image => "image",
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
    pub phosphor_icon: Option<String>,
    pub phosphor_label: String,
    pub phosphor_label_color: Color32,
    pub phosphor_label_size: MarkerLabelSize,
    pub text_value: String,
    pub text_size: MarkerLabelSize,
    pub image: Option<ImageFeature>,
    pub image_capture_active: bool,
}

impl Default for MarkerMeta {
    fn default() -> Self {
        Self {
            mode: MarkerMode::None,
            sidc: None,
            style: MarkerStyle::default(),
            milsymbol_builder: None,
            phosphor_icon: None,
            phosphor_label: String::new(),
            phosphor_label_color: Color32::WHITE,
            phosphor_label_size: MarkerLabelSize::Medium,
            text_value: String::new(),
            text_size: MarkerLabelSize::Medium,
            image: None,
            image_capture_active: false,
        }
    }
}

impl MarkerMeta {
    pub fn cancel(&mut self) {
        self.mode = MarkerMode::None;
        self.image_capture_active = false;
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

    pub fn select_symbol_preset(
        &mut self,
        sidc: &str,
        text_fields: &std::collections::HashMap<String, String>,
        outline: Option<bool>,
    ) {
        let clean = sidc.replace('-', "");
        let bytes = clean.as_bytes();
        let mut builder = MilSymbolBuilderState::default();
        if bytes.len() >= 16 && bytes.iter().all(u8::is_ascii_digit) {
            builder.context = bytes[2] as char;
            builder.sid = bytes[3] as char;
            builder.symbol_set = clean[4..6].to_owned();
            builder.status = bytes[6] as char;
            builder.hq_tf_dummy = bytes[7] as char;
            builder.echelon_mobility = clean[8..10].to_owned();
            builder.main_icon_code6 = clean[10..16].to_owned();
        }
        builder.outline = outline;
        builder.text = MilSymbolTextState::from_map(text_fields);
        self.milsymbol_builder = Some(builder);
        self.set_sidc(sidc.to_owned());
    }

    pub fn select_control_point(&mut self, point: &ControlPoint) {
        let builder = point.builder_state();
        self.set_sidc(builder.to_sidc());
        self.milsymbol_builder = Some(builder);
    }

    pub fn control_point(&self) -> Option<&'static ControlPoint> {
        (self.mode == MarkerMode::MilSymbol)
            .then(|| ControlPoint::from_sidc(self.sidc.as_deref()?))
            .flatten()
    }

    pub fn set_sidc(&mut self, sidc: String) {
        self.mode = MarkerMode::MilSymbol;
        self.sidc = Some(sidc);
    }

    pub fn select_phosphor_icon(&mut self, name: impl Into<String>) {
        self.mode = MarkerMode::PhosphorIcon;
        self.phosphor_icon = Some(name.into());
    }

    pub fn select_vehicle_model(&mut self) {
        self.mode = MarkerMode::VehicleModel;
        let model = self
            .phosphor_icon
            .as_deref()
            .and_then(VehicleModelIdentity::from_icon_identifier)
            .unwrap_or_else(|| {
                VehicleModelIdentity::catalogued(VehicleModelCategory::Aircraft, "A-10")
            });
        if self.style.color == Color32::BLACK {
            self.style.color = Color32::from_rgb(112, 132, 88);
        }
        self.phosphor_icon = Some(model.icon_identifier());
        self.phosphor_label = model.map_label().to_owned();
    }

    pub fn select_image(&mut self, image: Option<ImageFeature>) {
        self.mode = MarkerMode::Image;
        self.image = image;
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
        if !compact_ui() && *_button != MouseButton::Left {
            return EventPropagation::Propagate;
        }

        let (
            mode,
            sidc,
            style,
            milsymbol_builder,
            phosphor_icon,
            phosphor_label,
            phosphor_label_color,
            phosphor_label_size,
            text_value,
            text_size,
            image,
        ) = {
            let meta = self.marker_meta.read();

            if meta.mode == MarkerMode::Text && !crate::text::has_map_text(&meta.text_value) {
                return EventPropagation::Stop;
            }
            if meta.mode == MarkerMode::None {
                return EventPropagation::Propagate;
            }

            (
                meta.mode,
                meta.sidc.clone(),
                meta.style.clone(),
                meta.milsymbol_builder.clone(),
                meta.phosphor_icon.clone(),
                meta.phosphor_label.clone(),
                meta.phosphor_label_color,
                meta.phosphor_label_size,
                meta.text_value.clone(),
                meta.text_size,
                meta.image.clone(),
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
                        outline: builder.outline,
                        text_fields: builder.text.to_map(),
                    }),
                    None,
                )
            }

            MarkerMode::Text => EnvelopeBuilder::feature_build(
                (lat, lon),
                Geom::Text(Text {
                    value: text_value,
                    size: text_size.wire_value(),
                }),
                Some(dot_style(style.color)),
            ),

            MarkerMode::PhosphorIcon | MarkerMode::VehicleModel => EnvelopeBuilder::feature_build(
                (lat, lon),
                Geom::PhosphorIcon(PhosphorIcon {
                    name: phosphor_icon.unwrap_or_else(|| "map-pin".to_owned()),
                    label: phosphor_label,
                    label_rgba: Some(color_to_rgba(phosphor_label_color)),
                    label_size: phosphor_label_size.wire_value(),
                    size_points: MapSymbolSize::FeaturePhosphorIcon.points() as u32,
                }),
                Some(Style {
                    rgba: Some(color_to_rgba(style.color)),
                    stroke: 0.0,
                    size: MapSymbolSize::phosphor_icon_points(
                        MapSymbolSize::FeaturePhosphorIcon.points() as u32,
                    ),
                    fill: false,
                    fill_rgba: None,
                    ..Default::default()
                }),
            ),

            MarkerMode::Image => {
                let Some(image) = image else {
                    return EventPropagation::Stop;
                };
                EnvelopeBuilder::feature_build((lat, lon), Geom::Image(image), None)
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

fn dot_style(color: Color32) -> Style {
    Style {
        rgba: Some(color_to_rgba(color)),
        stroke: MapSymbolSize::FeatureStroke.points(),
        size: MapSymbolSize::FeatureDot.points(),
        fill: false,
        fill_rgba: None,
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

pub fn create_marker_handler(
    dispatcher: DispatcherHandle,
    marker_meta: MarkerStateHandle,
) -> MarkerHandler {
    MarkerHandler::new(dispatcher, marker_meta)
}
