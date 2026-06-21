use crate::{
    felrax_message::{StreamAnnounce, WebRtcSignal},
    gps::GpsLocation,
    map::{
        chat::{ChatHandle, ChatState},
        handler::{
            drawing::{DrawMeta, DrawMetaHandle},
            marker::{MarkerMeta, MarkerMetaHandle},
            milgraphic::{GraphicMeta, GraphicMetaHandle},
        },
        pli::{PliState, PliStateHandle},
        renderer::shape::SelectionItemsHandle,
    },
};
use egui::ahash::{HashMap, HashMapExt as _};
use parking_lot::RwLock;
use std::sync::Arc;

pub type MapStateHandle = Arc<RwLock<MapState>>;

pub struct MapState {
    pub pli: PliStateHandle,
    pub chat: ChatHandle,
    pub draw_meta: DrawMetaHandle,
    pub marker_meta: MarkerMetaHandle,
    pub graphic_meta: GraphicMetaHandle,
    pub selection_items: SelectionItemsHandle,
    pub current_gps: Option<GpsLocation>,
    pub active_streams: HashMap<String, StreamAnnounce>,
    pub pending_iroh_signals: Vec<WebRtcSignal>,
}

impl MapState {
    pub fn new() -> Self {
        Self {
            pli: Arc::new(RwLock::new(PliState::new())),
            chat: Arc::new(RwLock::new(ChatState::new())),
            draw_meta: Arc::new(RwLock::new(DrawMeta::default())),
            marker_meta: Arc::new(RwLock::new(MarkerMeta::default())),
            graphic_meta: Arc::new(RwLock::new(GraphicMeta::new())),
            selection_items: Arc::new(RwLock::new(HashMap::new())),
            current_gps: None,
            active_streams: HashMap::new(),
            pending_iroh_signals: Vec::new(),
        }
    }
}

impl Default for MapState {
    fn default() -> Self {
        Self::new()
    }
}
