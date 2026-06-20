pub mod chat;
pub mod controller;
pub mod handler;
pub mod layer;
pub mod pli;
pub mod renderer;
pub mod self_marker;
pub mod shape;
pub mod symbols;

use crate::map::{
    chat::{ChatHandle, ChatState},
    controller::ControllerEvent,
    handler::{
        drawing::{DrawMeta, DrawMetaHandle, DrawingInProgressHandle, DrawingMode},
        marker::{MarkerMeta, MarkerMetaHandle, MarkerMode},
        milgraphic::{GraphicMeta, GraphicMetaHandle},
    },
    layer::LayerManager,
    pli::{Pli, PliHandle},
    self_marker::{SelfMarker, SelfMarkerRef},
    shape::{LayerType, ShapeFeature},
};
use eframe::egui::Color32;
use egui::ahash::{HashMap, HashMapExt as _};
use galileo::{Map, layer::FeatureId};
use parking_lot::RwLock;
use std::{collections::VecDeque, sync::Arc};

pub type SelectionItemsHandle = Arc<RwLock<HashMap<FeatureId, LayerType>>>;

pub type SelfPlacedHandle = std::sync::Arc<
    parking_lot::RwLock<std::collections::HashMap<galileo::layer::FeatureId, String>>,
>;

pub fn screen_px_to_symbol_diameter(map: &Map, desired_px: f32) -> f32 {
    let dpi_scale = map.view().dpi_scale_factor();
    #[allow(unused_mut)]
    let mut diameter = desired_px / dpi_scale;

    // Android devices typically have much higher density so shrink the symbol size
    #[cfg(target_os = "android")]
    {
        const ANDROID_SHRINK: f32 = 0.25;
        diameter *= ANDROID_SHRINK;
    }

    diameter
}

pub fn screen_points_to_symbol_diameter_px(map: &Map, desired_points: f32) -> f32 {
    let ppp = map.view().dpi_scale_factor();

    desired_points * ppp
}

pub struct MapState {
    pub draw_meta: DrawMetaHandle,
    pub marker_meta: MarkerMetaHandle,
    pub graphic_meta: GraphicMetaHandle,
    pub drawing_in_progress: DrawingInProgressHandle,
    pub selection_items: SelectionItemsHandle,
    pub pli: PliHandle,
    pub chat: ChatHandle,
    pub layer_manager: LayerManager,
    pub self_marker: SelfMarkerRef,
    pub events: VecDeque<ControllerEvent>,
}

pub type OverlayHandle = Arc<RwLock<MapState>>;

impl MapState {
    pub fn new() -> Self {
        let drawing_mode: DrawingMode = Default::default();
        let draw_color: Color32 = Color32::WHITE;
        let draw_fill: bool = false;
        let drawing_in_progress: DrawingInProgressHandle =
            Arc::new(RwLock::new(Default::default()));

        let draw_meta = DrawMeta {
            mode: drawing_mode,
            color: draw_color,
            fill: draw_fill,
        };

        let layer_manager = LayerManager::new();

        let marker_mode: MarkerMode = Default::default();
        let marker_color: Color32 = Color32::WHITE;

        let marker_meta = MarkerMeta {
            mode: marker_mode,
            color: marker_color,
            sidc: Some(String::from("SFGP------*****")),
            milsymbol_builder: Some(Default::default()),
        };

        let graphic_meta = GraphicMeta::new();

        let self_marker = Arc::new(RwLock::new(SelfMarker::new()));
        let pli = Arc::new(RwLock::new(Pli::new()));

        let chat = Arc::new(RwLock::new(ChatState::default()));

        Self {
            draw_meta: Arc::new(RwLock::new(draw_meta)),
            marker_meta: Arc::new(RwLock::new(marker_meta)),
            graphic_meta: Arc::new(RwLock::new(graphic_meta)),
            drawing_in_progress,
            layer_manager,
            self_marker,
            selection_items: Arc::new(RwLock::new(HashMap::new())),
            pli,
            chat,
            events: VecDeque::new(),
        }
    }
}
