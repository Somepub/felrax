use crate::{
    felrax_message::{Feature, StreamAnnounce, WebRtcSignal},
    group::GroupId,
    map::{
        chat::ChatHandle,
        handler::{DrawingStateHandle, GraphicMetaHandle, MarkerStateHandle},
        object_info::MapObjectInfoStore,
        pli::PliStateHandle,
        route::RouteHistoryStore,
        route::RouteStateHandle,
    },
    platform::gps::{
        GpsStateHandle, LocationReportState, LocationReportStateHandle, LocationStatusHandle,
    },
};
use egui::ahash::{HashMap, HashMapExt as _, HashSet};
use galileo_types::cartesian::Point2;
use parking_lot::RwLock;
use std::collections::VecDeque;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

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

#[derive(Debug, Clone, Copy)]
pub struct MapClickContext {
    pub screen_position: Point2,
    pub latitude: f64,
    pub longitude: f64,
}

pub struct MapState {
    pub pli: PliStateHandle,
    pub routes: RouteStateHandle,
    pub route_history: RouteHistoryStore,
    pub chat: ChatHandle,
    pub draw_meta: DrawingStateHandle,
    pub marker_meta: MarkerStateHandle,
    pub graphic_meta: GraphicMetaHandle,
    pub drawing_in_progress: DrawingInProgressHandle,
    pub current_gps: GpsStateHandle,
    pub current_gps_cached: Arc<AtomicBool>,
    pub location_status: LocationStatusHandle,
    pub location_report: LocationReportStateHandle,
    pub active_streams: HashMap<(GroupId, String), StreamAnnounce>,
    pub pending_iroh_signals: Vec<(GroupId, WebRtcSignal)>,
    pub selected_features: Arc<RwLock<Vec<String>>>,
    pub selection_screen_position: Arc<RwLock<Option<Point2>>>,
    pub selection_coordinates: Arc<RwLock<Option<(f64, f64)>>>,
    pub add_menu_request: Arc<RwLock<Option<MapClickContext>>>,
    pub empty_map_click: Arc<RwLock<Option<MapClickContext>>>,
    pub manual_location_mode: Arc<AtomicBool>,
    pub object_info: Arc<RwLock<MapObjectInfoStore>>,
    pub hidden_feature_uids: Arc<RwLock<HashSet<String>>>,
    pub pending_feature_shares: Arc<RwLock<VecDeque<Feature>>>,
}

impl MapState {
    pub fn new() -> Self {
        Self {
            pli: PliStateHandle::default(),
            routes: RouteStateHandle::default(),
            route_history: RouteHistoryStore::default(),
            chat: ChatHandle::default(),
            draw_meta: DrawingStateHandle::default(),
            marker_meta: MarkerStateHandle::default(),
            graphic_meta: GraphicMetaHandle::default(),
            drawing_in_progress: DrawingInProgressHandle::default(),
            current_gps: GpsStateHandle::default(),
            current_gps_cached: Arc::new(AtomicBool::new(false)),
            location_status: LocationStatusHandle::default(),
            location_report: Arc::new(RwLock::new(LocationReportState::default())),
            active_streams: HashMap::new(),
            pending_iroh_signals: Vec::new(),
            selected_features: Arc::new(RwLock::new(Vec::new())),
            selection_screen_position: Arc::new(RwLock::new(None)),
            selection_coordinates: Arc::new(RwLock::new(None)),
            add_menu_request: Arc::new(RwLock::new(None)),
            empty_map_click: Arc::new(RwLock::new(None)),
            manual_location_mode: Arc::new(AtomicBool::new(false)),
            object_info: Arc::new(RwLock::new(MapObjectInfoStore::default())),
            hidden_feature_uids: Arc::new(RwLock::new(HashSet::default())),
            pending_feature_shares: Arc::new(RwLock::new(VecDeque::new())),
        }
    }
}

impl MapState {
    pub fn attach_route_history(&mut self, history: RouteHistoryStore) {
        self.route_history = history;
    }

    pub fn record_route(&self, update: &crate::map::pli::PliLocationUpdate) {
        self.record_route_with_source(update, crate::map::route::RoutePointSource::Live);
    }

    pub fn record_route_with_source(
        &self,
        update: &crate::map::pli::PliLocationUpdate,
        source: crate::map::route::RoutePointSource,
    ) {
        self.routes.write().record_with_source(update, source);
        self.route_history.queue();
    }

    pub fn record_routes_with_source(
        &self,
        updates: &[crate::map::pli::PliLocationUpdate],
        source: crate::map::route::RoutePointSource,
    ) {
        if updates.is_empty() {
            return;
        }
        self.routes.write().record_many_with_source(updates, source);
        self.route_history.queue();
    }

    pub fn mark_empty_map_clicked(&self, context: MapClickContext) {
        *self.empty_map_click.write() = Some(context);
    }

    pub fn take_empty_map_clicked(&self) -> Option<MapClickContext> {
        self.empty_map_click.write().take()
    }

    pub fn set_manual_location_mode(&self, active: bool) {
        self.manual_location_mode.store(active, Ordering::Relaxed);
    }

    pub fn is_manual_location_mode(&self) -> bool {
        self.manual_location_mode.load(Ordering::Relaxed)
    }

    pub fn set_current_gps_cached(&self, cached: bool) {
        self.current_gps_cached.store(cached, Ordering::Relaxed);
    }

    pub fn is_current_gps_cached(&self) -> bool {
        self.current_gps_cached.load(Ordering::Relaxed)
    }
}

impl Default for MapState {
    fn default() -> Self {
        Self::new()
    }
}
