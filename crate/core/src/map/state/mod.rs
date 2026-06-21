use crate::{
    gps::GpsLocation,
    map::{
        chat::ChatState,
        controller::CameraEvent,
        handler::{drawing::DrawMeta, milgraphic::GraphicMeta},
        pli::PliState,
    },
};
use parking_lot::RwLock;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

pub type MapStateHandle = Arc<RwLock<MapState>>;

pub struct MapState {
    pub pli: Arc<RwLock<PliState>>,
    pub chat: Arc<RwLock<ChatState>>,
    pub draw_meta: DrawMetaHandle,
    pub marker_meta: MarkerMetaHandle,
    pub graphic_meta: GraphicMetaHandle,
    pub selection_items: SelectionItemsHandle,
    pub bubble_click: Arc<RwLock<BubbleClickState>>,
    pub current_gps: Option<GpsLocation>,
}

impl MapState {
    pub fn new() -> Self {
        Self {
            pli: Arc::new(RwLock::new(PliState::new())),
            chat: Arc::new(RwLock::new(ChatState::new())),
            draw_meta: Arc::new(RwLock::new(DrawMeta::new())),
            marker_meta: Arc::new(RwLock::new(MarkerMeta::new())),
            graphic_meta: Arc::new(RwLock::new(GraphicMeta::new())),
            selection_items: Arc::new(RwLock::new(HashMap::new())),
            bubble_click: Arc::new(RwLock::new(BubbleClickState::default())),
            current_gps: None,
        }
    }
}

impl Default for MapState {
    fn default() -> Self {
        Self::new()
    }
}
