//! Runtime state types and access for the map model.

use crate::map;
use crate::{
    felrax_message::{CameraSignal, Feature, StreamAnnounce},
    group::GroupId,
    map::{
        chat::ChatHandle,
        handler::{DrawingStateHandle, GraphicMetaHandle, MarkerStateHandle},
        object_info::{MapObjectInfoStore, MapObjectPayload},
        pli::PliStateHandle,
        route::RouteHistoryStore,
        route::RouteStateHandle,
    },
    platform::location::{
        GpsStateHandle, LocationReportState, LocationReportStateHandle, LocationStatusHandle,
    },
};
use ahash::HashSet;
use galileo_types::cartesian::Point2;
use parking_lot::{Mutex, RwLock};
use std::collections::VecDeque;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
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

#[derive(Clone, Default)]
pub(crate) struct CameraUiEventQueue {
    events: Arc<Mutex<VecDeque<CameraUiEvent>>>,
}

impl CameraUiEventQueue {
    pub(crate) fn push(&self, event: CameraUiEvent) {
        const CAMERA_EVENT_LIMIT: usize = 64;
        let mut events = self.events.lock();

        match &event {
            CameraUiEvent::Stream {
                group_id,
                stream,
                sent_at,
                ..
            } => {
                if events.iter().any(|queued| {
                    matches!(queued, CameraUiEvent::Stream { group_id: queued_group, stream: queued_stream, sent_at: queued_at, .. }
                        if queued_group == group_id && queued_stream.stream_uid == stream.stream_uid && queued_at > sent_at)
                }) {
                    return;
                }
                events.retain(|queued| {
                    !matches!(queued, CameraUiEvent::Stream { group_id: queued_group, stream: queued_stream, .. }
                        if queued_group == group_id && queued_stream.stream_uid == stream.stream_uid)
                });
            }
            CameraUiEvent::IrohOffer {
                group_id, signal, ..
            } => {
                events.retain(|queued| {
                    !matches!(queued, CameraUiEvent::IrohOffer { group_id: queued_group, signal: queued_signal, .. }
                        if queued_group == group_id
                            && queued_signal.from_uid == signal.from_uid
                            && queued_signal.to_uid == signal.to_uid
                            && queued_signal.r#type == signal.r#type
                            && queued_signal.payload == signal.payload)
                });
            }
        }

        if events.len() >= CAMERA_EVENT_LIMIT {
            events.pop_front();
        }
        events.push_back(event);
    }

    fn take_all(&self) -> VecDeque<CameraUiEvent> {
        std::mem::take(&mut *self.events.lock())
    }
}

#[cfg(test)]
mod camera_event_tests {
    use super::{CameraUiEvent, MapState, StreamAnnounce};
    #[test]
    fn queued_stream_keeps_newest_announcement() {
        let state = MapState::default();
        let event = |sent_at, active| CameraUiEvent::Stream {
            group_id: 1,
            stream: StreamAnnounce {
                stream_uid: "camera".to_owned(),
                active,
                ..Default::default()
            },
            callsign: String::new(),
            sent_at,
        };
        state.queue_camera_ui_event(event(100, true));
        state.queue_camera_ui_event(event(99, false));
        let events = state.take_camera_ui_events();
        assert_eq!(events.len(), 1);
        assert!(
            matches!(events.front(), Some(CameraUiEvent::Stream { stream, sent_at: 100, .. }) if stream.active)
        );
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MapClickContext {
    pub screen_position: Point2,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone)]
pub(crate) struct MapSelectionHandles {
    pub selected_features: Arc<RwLock<Vec<String>>>,
    pub selection_screen_position: Arc<RwLock<Option<Point2>>>,
    pub selection_coordinates: Arc<RwLock<Option<(f64, f64)>>>,
    pub pending_selection_position: Arc<RwLock<Option<Point2>>>,
    pub add_menu_request: Arc<RwLock<Option<MapClickContext>>>,
    pub empty_map_click: Arc<RwLock<Option<MapClickContext>>>,
    pub object_info: Arc<RwLock<MapObjectInfoStore>>,
    pub hidden_feature_uids: Arc<RwLock<HashSet<String>>>,
}

#[derive(Clone)]
pub struct MapSelectionUiHandles {
    pub selected_features: Arc<RwLock<Vec<String>>>,
    pub selection_screen_position: Arc<RwLock<Option<Point2>>>,
    pub selection_coordinates: Arc<RwLock<Option<(f64, f64)>>>,
    pub pending_selection_position: Arc<RwLock<Option<Point2>>>,
    pub object_info: Arc<RwLock<MapObjectInfoStore>>,
    pub pli: PliStateHandle,
    pub chat: ChatHandle,
    pub current_gps: GpsStateHandle,
    pub pending_feature_shares: Arc<RwLock<VecDeque<Feature>>>,
}

#[derive(Debug, Clone)]
pub enum MapTaskUiRequest {
    Browse { external_reference: Option<String> },
    Create { external_reference: Option<String> },
    SelectLocation { external_reference: Option<String> },
}

pub struct MapTaskUiRegistration(Arc<AtomicUsize>);

impl Drop for MapTaskUiRegistration {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct MapState {
    task_ui_views: Arc<AtomicUsize>,
    pub task_ui_request: Arc<RwLock<Option<MapTaskUiRequest>>>,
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
    pub(crate) camera_ui_events: CameraUiEventQueue,
    pub selected_features: Arc<RwLock<Vec<String>>>,
    pub selection_screen_position: Arc<RwLock<Option<Point2>>>,
    pub selection_coordinates: Arc<RwLock<Option<(f64, f64)>>>,
    pub pending_selection_position: Arc<RwLock<Option<Point2>>>,
    pub add_menu_request: Arc<RwLock<Option<MapClickContext>>>,
    pub empty_map_click: Arc<RwLock<Option<MapClickContext>>>,
    pub manual_location_mode: Arc<AtomicBool>,
    pub object_editing: Arc<AtomicBool>,
    pub object_info: Arc<RwLock<MapObjectInfoStore>>,
    pub hidden_feature_uids: Arc<RwLock<HashSet<String>>>,
    pub pending_feature_shares: Arc<RwLock<VecDeque<Feature>>>,
    pub confirmed_share_requests: Arc<RwLock<HashSet<String>>>,
}

impl MapState {
    /// Queue a feature for the group picker, requiring explicit confirmation.
    pub fn request_feature_share(&self, uid: &str) -> Result<(), String> {
        let objects = self.object_info.try_read().ok_or("Map objects are busy")?;
        let Some(MapObjectPayload::Feature(feature)) =
            objects.get(uid).map(|object| &object.payload)
        else {
            return Err("Map feature is not ready".into());
        };
        let mut pending = self
            .pending_feature_shares
            .try_write()
            .ok_or("Map sharing is busy")?;
        let mut confirmations = self
            .confirmed_share_requests
            .try_write()
            .ok_or("Map sharing is busy")?;
        confirmations.insert(feature.uid.clone());
        if !pending.iter().any(|item| item.uid == feature.uid) {
            pending.push_back(feature.clone());
        }
        Ok(())
    }

    pub(crate) fn selection_handles(&self) -> MapSelectionHandles {
        MapSelectionHandles {
            selected_features: self.selected_features.clone(),
            selection_screen_position: self.selection_screen_position.clone(),
            selection_coordinates: self.selection_coordinates.clone(),
            pending_selection_position: self.pending_selection_position.clone(),
            add_menu_request: self.add_menu_request.clone(),
            empty_map_click: self.empty_map_click.clone(),
            object_info: self.object_info.clone(),
            hidden_feature_uids: self.hidden_feature_uids.clone(),
        }
    }

    pub fn selection_ui_handles(&self) -> MapSelectionUiHandles {
        MapSelectionUiHandles {
            selected_features: self.selected_features.clone(),
            selection_screen_position: self.selection_screen_position.clone(),
            selection_coordinates: self.selection_coordinates.clone(),
            pending_selection_position: self.pending_selection_position.clone(),
            object_info: self.object_info.clone(),
            pli: self.pli.clone(),
            chat: self.chat.clone(),
            current_gps: self.current_gps.clone(),
            pending_feature_shares: self.pending_feature_shares.clone(),
        }
    }

    pub fn new() -> Self {
        Self {
            task_ui_views: Arc::default(),
            task_ui_request: Arc::default(),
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
            camera_ui_events: CameraUiEventQueue::default(),
            selected_features: Arc::new(RwLock::new(Vec::new())),
            selection_screen_position: Arc::new(RwLock::new(None)),
            selection_coordinates: Arc::new(RwLock::new(None)),
            pending_selection_position: Arc::new(RwLock::new(None)),
            add_menu_request: Arc::new(RwLock::new(None)),
            empty_map_click: Arc::new(RwLock::new(None)),
            manual_location_mode: Arc::new(AtomicBool::new(false)),
            object_editing: Arc::new(AtomicBool::new(false)),
            object_info: Arc::new(RwLock::new(MapObjectInfoStore::default())),
            hidden_feature_uids: Arc::new(RwLock::new(HashSet::default())),
            pending_feature_shares: Arc::new(RwLock::new(VecDeque::new())),
            confirmed_share_requests: Arc::new(RwLock::new(HashSet::default())),
        }
    }
}

impl MapState {
    pub fn register_task_ui(&self) -> MapTaskUiRegistration {
        self.task_ui_views.fetch_add(1, Ordering::SeqCst);
        MapTaskUiRegistration(self.task_ui_views.clone())
    }

    pub fn has_task_ui(&self) -> bool {
        self.task_ui_views.load(Ordering::SeqCst) != 0
    }

    pub fn queue_camera_ui_event(&self, event: CameraUiEvent) {
        self.camera_ui_events.push(event);
    }

    pub fn take_camera_ui_events(&self) -> VecDeque<CameraUiEvent> {
        self.camera_ui_events.take_all()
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

    /// Take queued map clicks without waiting for another thread.
    pub fn try_take_map_requests(
        &self,
    ) -> Option<(Option<MapClickContext>, Option<MapClickContext>)> {
        let mut empty_map_click = self.empty_map_click.try_write()?;
        let mut add_menu_request = self.add_menu_request.try_write()?;
        Some((empty_map_click.take(), add_menu_request.take()))
    }

    pub fn set_manual_location_mode(&self, active: bool) {
        self.manual_location_mode.store(active, Ordering::Relaxed);
    }

    pub fn is_manual_location_mode(&self) -> bool {
        self.manual_location_mode.load(Ordering::Relaxed)
    }

    pub fn set_object_editing(&self, active: bool) {
        self.object_editing.store(active, Ordering::Relaxed);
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
