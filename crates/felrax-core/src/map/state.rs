//! Runtime state types and access for the map model.

use crate::map;
use crate::{
    felrax_message::{CameraSignal, Feature, StreamAnnounce},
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
use ahash::HashSet;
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

#[derive(Debug, Clone)]
pub enum CameraUiEvent {
    Stream {
        group_id: GroupId,
        stream: StreamAnnounce,
        callsign: String,
        sent_at: u64,
    },
    IrohOffer {
        group_id: GroupId,
        signal: CameraSignal,
        callsign: String,
    },
}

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
    pub camera_ui_events: VecDeque<CameraUiEvent>,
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
            camera_ui_events: VecDeque::new(),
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
    pub fn queue_camera_ui_event(&mut self, event: CameraUiEvent) {
        const CAMERA_EVENT_LIMIT: usize = 64;

        match &event {
            CameraUiEvent::Stream {
                group_id, stream, ..
            } => {
                self.camera_ui_events.retain(|queued| {
                    !matches!(queued, CameraUiEvent::Stream { group_id: queued_group, stream: queued_stream, .. }
                        if queued_group == group_id && queued_stream.stream_uid == stream.stream_uid)
                });
            }
            CameraUiEvent::IrohOffer {
                group_id, signal, ..
            } => {
                self.camera_ui_events.retain(|queued| {
                    !matches!(queued, CameraUiEvent::IrohOffer { group_id: queued_group, signal: queued_signal, .. }
                        if queued_group == group_id
                            && queued_signal.from_uid == signal.from_uid
                            && queued_signal.to_uid == signal.to_uid
                            && queued_signal.r#type == signal.r#type
                            && queued_signal.payload == signal.payload)
                });
            }
        }

        if self.camera_ui_events.len() >= CAMERA_EVENT_LIMIT {
            self.camera_ui_events.pop_front();
        }
        self.camera_ui_events.push_back(event);
    }

    pub fn take_camera_ui_events(&mut self) -> VecDeque<CameraUiEvent> {
        std::mem::take(&mut self.camera_ui_events)
    }

    pub fn attach_route_history(&mut self, history: RouteHistoryStore) {
        self.route_history = history;
    }

    pub fn record_route(&self, update: &map::pli::PliLocationUpdate) {
        self.record_route_with_source(update, map::route::RoutePointSource::Live);
    }

    pub fn record_route_with_source(
        &self,
        update: &map::pli::PliLocationUpdate,
        source: map::route::RoutePointSource,
    ) {
        self.routes.write().record_with_source(update, source);
        self.route_history.queue();
    }

    pub fn record_routes_with_source(
        &self,
        updates: &[map::pli::PliLocationUpdate],
        source: map::route::RoutePointSource,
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
