use crate::{
    felrax_message::{StreamAnnounce, WebRtcSignal},
    map::{
        chat::{ChatHandle, ChatState},
        handler::{
            drawing::{DrawingState, DrawingStateHandle},
            marker::{MarkerMeta, MarkerStateHandle},
            milgraphic::{GraphicMeta, GraphicMetaHandle},
        },
        pli::{PliState, PliStateHandle},
    },
    platform::gps::GpsLocation,
};
use egui::ahash::{HashMap, HashMapExt as _};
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
    pub current_gps: Option<GpsLocation>,
    pub active_streams: HashMap<String, StreamAnnounce>,
    pub pending_iroh_signals: Vec<WebRtcSignal>,
    pub selected_features: Arc<RwLock<Vec<String>>>,
}

impl MapState {
    pub fn new() -> Self {
        Self {
            pli: Arc::new(RwLock::new(PliState::new())),
            chat: Arc::new(RwLock::new(ChatState::new())),
            draw_meta: Arc::new(RwLock::new(DrawingState::default())),
            marker_meta: Arc::new(RwLock::new(MarkerMeta::default())),
            graphic_meta: Arc::new(RwLock::new(GraphicMeta::new())),
            drawing_in_progress: Arc::new(RwLock::new(DrawingInProgress::default())),
            current_gps: None,
            active_streams: HashMap::new(),
            pending_iroh_signals: Vec::new(),
            selected_features: Arc::new(RwLock::new(Vec::new())),
        }
    }
}

impl Default for MapState {
    fn default() -> Self {
        Self::new()
    }
}
