use crate::{
    felrax_message::{StreamAnnounce, WebRtcSignal},
    map::{
        chat::ChatHandle,
        handler::{DrawingStateHandle, GraphicMetaHandle, MarkerStateHandle},
        object_info::MapObjectInfoStore,
        pli::PliStateHandle,
    },
    platform::gps::GpsStateHandle,
};
use egui::ahash::{HashMap, HashMapExt as _, HashSet};
use galileo_types::cartesian::Point2;
use parking_lot::RwLock;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct DrawingInProgress {
    pub first_point: Option<Point2>,
}

impl DrawingInProgress {
    pub fn new() -> Self {
        Self { first_point: None }
    }

    pub fn clear(&mut self) {
        self.first_point = None;
    }
}

impl Default for DrawingInProgress {
    fn default() -> Self {
        Self::new()
    }
}

pub type DrawingInProgressHandle = Arc<RwLock<DrawingInProgress>>;

pub type MapStateHandle = Arc<RwLock<MapState>>;

pub struct MapState {
    pub pli: PliStateHandle,
    pub chat: ChatHandle,
    pub draw_meta: DrawingStateHandle,
    pub marker_meta: MarkerStateHandle,
    pub graphic_meta: GraphicMetaHandle,
    pub drawing_in_progress: DrawingInProgressHandle,
    pub current_gps: GpsStateHandle,
    pub active_streams: HashMap<String, StreamAnnounce>,
    pub pending_iroh_signals: Vec<WebRtcSignal>,
    pub selected_features: Arc<RwLock<Vec<String>>>,
    pub selection_screen_position: Arc<RwLock<Option<Point2>>>,
    pub object_info: Arc<RwLock<MapObjectInfoStore>>,
    pub hidden_object_uids: Arc<RwLock<HashSet<String>>>,
}

impl MapState {
    pub fn new() -> Self {
        Self {
            pli: PliStateHandle::default(),
            chat: ChatHandle::default(),
            draw_meta: DrawingStateHandle::default(),
            marker_meta: MarkerStateHandle::default(),
            graphic_meta: GraphicMetaHandle::default(),
            drawing_in_progress: DrawingInProgressHandle::default(),
            current_gps: GpsStateHandle::default(),
            active_streams: HashMap::new(),
            pending_iroh_signals: Vec::new(),
            selected_features: Arc::new(RwLock::new(Vec::new())),
            selection_screen_position: Arc::new(RwLock::new(None)),
            object_info: Arc::new(RwLock::new(MapObjectInfoStore::default())),
            hidden_object_uids: Arc::new(RwLock::new(HashSet::default())),
        }
    }
}

impl Default for MapState {
    fn default() -> Self {
        Self::new()
    }
}
