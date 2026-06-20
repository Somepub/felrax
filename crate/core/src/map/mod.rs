pub mod chat;
pub mod controller;
pub mod events;
pub mod handler;
pub mod layer;
pub mod pli;
pub mod renderer;
pub mod self_marker;
pub mod shape;
pub mod symbols;

pub use events::{CameraEvent, ControllerEvent};

use crate::map::{
    chat::{ChatHandle, ChatState},
    handler::{
        drawing::{DrawMeta, DrawMetaHandle, DrawingInProgressHandle, DrawingMode},
        marker::{MarkerMeta, MarkerMetaHandle, MarkerMode},
        milgraphic::{GraphicMeta, GraphicMetaHandle},
    },
    layer::LayerManager,
    pli::{Pli, PliHandle},
    self_marker::{SelfMarker, SelfMarkerRef},
    shape::{LayerType, SelectionItemsHandle, SelfPlacedHandle},
};
use eframe::egui::Color32;
use egui::ahash::{HashMap, HashMapExt as _};
use parking_lot::RwLock;
use std::{collections::VecDeque, sync::Arc};

pub use shape::{
    ShapeFeature, ShapeStyle, ShapeSymbol, screen_points_to_symbol_diameter_px,
    screen_px_to_symbol_diameter,
};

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
    pub camera_events: VecDeque<CameraEvent>,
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
            camera_events: VecDeque::new(),
        }
    }
}
