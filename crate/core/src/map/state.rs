use crate::map::{
    chat::{ChatHandle, ChatState},
    controller::events::{CameraEvent, ControllerEvent},
    handler::{
        drawing::{DrawMeta, DrawMetaHandle, DrawingInProgressHandle, DrawingMode},
        marker::{MarkerMeta, MarkerMetaHandle, MarkerMode},
        milgraphic::{GraphicMeta, GraphicMetaHandle},
    },
    pli::{PliHandle, PliState},
    shape::SelectionItemsHandle,
};
use eframe::egui::Color32;
use egui::ahash::{HashMap, HashMapExt as _};
use parking_lot::RwLock;
use std::{collections::VecDeque, sync::Arc};

pub struct MapState {
    pub draw_meta: DrawMetaHandle,
    pub marker_meta: MarkerMetaHandle,
    pub graphic_meta: GraphicMetaHandle,
    pub drawing_in_progress: DrawingInProgressHandle,

    pub selection_items: SelectionItemsHandle,
    pub chat: ChatHandle,

    pub pli: PliHandle,

    pub events: VecDeque<ControllerEvent>,
    pub camera_events: VecDeque<CameraEvent>,
}

pub type OverlayHandle = Arc<RwLock<MapState>>;

impl MapState {
    pub fn new() -> Self {
        let draw_meta = DrawMeta {
            mode: DrawingMode::default(),
            color: Color32::WHITE,
            fill: false,
        };

        let marker_meta = MarkerMeta {
            mode: MarkerMode::default(),
            color: Color32::WHITE,
            sidc: Some(String::from("SFGP------*****")),
            milsymbol_builder: Some(Default::default()),
        };

        Self {
            draw_meta: Arc::new(RwLock::new(draw_meta)),
            marker_meta: Arc::new(RwLock::new(marker_meta)),
            graphic_meta: Arc::new(RwLock::new(GraphicMeta::new())),
            drawing_in_progress: Arc::new(RwLock::new(Default::default())),

            selection_items: Arc::new(RwLock::new(HashMap::new())),
            chat: Arc::new(RwLock::new(ChatState::default())),

            pli: Arc::new(RwLock::new(PliState::new())),

            events: VecDeque::new(),
            camera_events: VecDeque::new(),
        }
    }
}
