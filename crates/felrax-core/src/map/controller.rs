//! Map input, network events, persistence, and outbound updates.

mod camera;
mod chat;
mod discovery_events;
mod feature;
mod feature_input;
mod gps;
mod helpers;
mod input;
mod interaction_input;
mod location_reporting;
mod maintenance_input;
mod network;
mod outbound;
mod persistence;

use crate::map;
use crate::{
    camera::VideoCodec,
    diagnostics::{feature_kind, short_binary_id, short_id},
    envelope::{EnvelopeBuilder, builder},
    felrax_discovery::{DiscoveryPacket, discovery_packet},
    felrax_message::{
        ApplicationContent, CameraSignal, ChatMessage, DiscoveryPayload, Feature, GroupMemberRole,
        GroupMemberStatus, GroupProtocol, Pli, StreamAnnounce, StreamTransport, command::Cmd,
    },
    group::{
        self, GroupId, MemberStatus, discovery, display_group_id,
        presence::{DEFAULT_PRESENCE_TTL_SECS, PRESENCE_LIVE_WINDOW_SECS},
    },
    map::{
        LocalMapCheckpointStore, LocalMapStore, LocalPersistenceSnapshot, MapError, MapObjectInfo,
        MapObjectPayload,
        chat::ChatHistoryStore,
        pli::{PLI_REMOVE_AFTER_SECS, PliFreshness, PliLocationUpdate},
        renderer::{FeatureSource, RenderEvent, RendererHandle},
        state::{MapSelectionHandles, MapStateHandle},
    },
    network::{
        bus::{NetworkBus, PublishObserver, PublishPolicy, PublishUpdateKind},
        protocol_worker::{GroupMessageWorkerHandle, OutboundGroupMessage, OutboundObjectUpdate},
    },
    platform::location::{GpsLocation, GpsOrigin, LastKnownLocationStore},
    profile::{
        Identity, NotificationSettings, ProfileHandle, ProfileStoreHandle, uid_for_public_key,
    },
    tak::TakOutboundMessage,
    time::now_ts,
};
pub use camera::{CameraInput, CameraReceiver};
pub use chat::{ChatInput, ChatReceiver};
pub use feature::FeatureReceiver;
use galileo::Map;
pub use gps::GpsReceiver;
pub(crate) use helpers::command_publish_policy;
use helpers::{command_log_summary, command_object_id, prepare_local_restore};
pub use input::{FeatureInput, InputEvent, InputReceiver, InteractionInput, MaintenanceInput};
pub use network::GroupApplicationReceiver;
pub(crate) use persistence::RestoredMapObject;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

const PLI_GROUP_SPACING: web_time::Duration = web_time::Duration::from_millis(300);
const EARTH_RADIUS_METERS: f64 = 6_371_000.0;

fn distance_meters(a: &GpsLocation, b: &GpsLocation) -> f64 {
    let latitude_delta = (b.latitude - a.latitude).to_radians();
    let longitude_delta = (b.longitude - a.longitude).to_radians();
    let latitude_a = a.latitude.to_radians();
    let latitude_b = b.latitude.to_radians();
    let haversine = ((latitude_delta * 0.5).sin().powi(2)
        + latitude_a.cos() * latitude_b.cos() * (longitude_delta * 0.5).sin().powi(2))
    .clamp(0.0, 1.0);
    2.0 * EARTH_RADIUS_METERS * haversine.sqrt().atan2((1.0 - haversine).sqrt())
}
#[derive(Debug, Clone, Copy, Default)]
pub struct ControllerResult {
    pub map_changed: bool,
    pub ui_changed: bool,
}

impl ControllerResult {
    pub fn unchanged() -> Self {
        Self {
            map_changed: false,
            ui_changed: false,
        }
    }

    pub fn changed() -> Self {
        Self {
            map_changed: true,
            ui_changed: true,
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.map_changed |= other.map_changed;
        self.ui_changed |= other.ui_changed;
    }
}
#[derive(Debug, Clone)]
pub enum CameraEvent {
    StreamAnnounce {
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

pub struct MapController {
    pub map_state: MapStateHandle,
    selection: MapSelectionHandles,
    camera_ui_events: map::state::CameraUiEventQueue,
    pub renderer: RendererHandle,
    pub profile: ProfileHandle,
    own_uid: String,
    notification_settings: NotificationSettings,
    profile_store: ProfileStoreHandle,
    protocol_worker: GroupMessageWorkerHandle,
    discovery: group::discovery::DiscoveryServiceHandle,
    last_pli_broadcast_at: Option<u64>,
    last_pli_origin: Option<GpsOrigin>,
    last_pli_location: Option<GpsLocation>,
    pending_pli: BTreeMap<GroupId, GpsLocation>,
    pli_in_flight: BTreeMap<GroupId, GpsLocation>,
    next_pli_group_send_at: Option<web_time::Instant>,
    camera_stream_groups: Vec<GroupId>,
    active_camera_stream: Option<(String, StreamTransport, VideoCodec)>,
    camera_offer_payload: Option<Arc<parking_lot::Mutex<Option<String>>>>,
    last_camera_stream_announce_at: Option<web_time::Instant>,
    local_map_store: LocalMapStore,
    tak_objects_persistent: bool,
    chat_history: ChatHistoryStore,
    last_known_location: LastKnownLocationStore,
    profile_identity_refresh_dirty: bool,
    profile_identity_updates: VecDeque<(String, String)>,
    local_restore: VecDeque<MapObjectInfo>,
    local_restore_total: usize,
    local_restore_events: Vec<RestoredMapObject>,
    local_restore_watermarks: Vec<(GroupId, String, u64)>,
    pending_feature_removals: BTreeMap<GroupId, BTreeSet<String>>,
    feature_forwarder: Option<crossbeam_channel::Sender<FeatureInput>>,
    tak_forwarder: Option<crossbeam_channel::Sender<TakOutboundMessage>>,
    connected_tak_servers: BTreeSet<String>,
    last_tak_pli_broadcast_at: BTreeMap<String, u64>,
    removed_object_timestamps: BTreeMap<String, u64>,
}

impl MapController {
    pub fn new(
        profile_store: ProfileStoreHandle,
        protocol_worker: GroupMessageWorkerHandle,
    ) -> Self {
        let last_known_location =
            LastKnownLocationStore::open(profile_store.data_dir(), profile_store.is_persistent());
        let discovery = Arc::new(group::discovery::DiscoveryService::new(Arc::new(
            NetworkBus::new(),
        )));
        Self::new_with_discovery(
            profile_store,
            protocol_worker,
            last_known_location,
            discovery,
        )
    }

    pub fn new_with_last_known_location(
        profile_store: ProfileStoreHandle,
        protocol_worker: GroupMessageWorkerHandle,
        last_known_location: LastKnownLocationStore,
    ) -> Self {
        let discovery = Arc::new(group::discovery::DiscoveryService::new(Arc::new(
            NetworkBus::new(),
        )));
        Self::new_with_discovery(
            profile_store,
            protocol_worker,
            last_known_location,
            discovery,
        )
    }

    pub fn new_with_discovery(
        profile_store: ProfileStoreHandle,
        protocol_worker: GroupMessageWorkerHandle,
        last_known_location: LastKnownLocationStore,
        discovery: group::discovery::DiscoveryServiceHandle,
    ) -> Self {
        let profile = profile_store.profile();
        let (own_uid, notification_settings, tak_objects_persistent, marker_sizes) = {
            let profile = profile.read();
            (
                profile.identity.uid.clone(),
                profile.settings.notifications.clone(),
                profile.settings.tak_objects_persistent,
                profile.settings.marker_sizes,
            )
        };
        let renderer = RendererHandle::default();
        renderer.write().set_marker_sizes(marker_sizes);
        let local_map_store =
            LocalMapStore::open(profile_store.data_dir(), profile_store.is_persistent());
        let chat_history =
            ChatHistoryStore::open(profile_store.data_dir(), profile_store.is_persistent());
        let map_state = MapStateHandle::default();
        let selection = map_state.read().selection_handles();
        let camera_ui_events = map_state.read().camera_ui_events.clone();
        let route_history = map::route::RouteHistoryStore::open(
            profile_store.data_dir(),
            profile_store.is_persistent(),
            map_state.read().routes.clone(),
        );
        map_state.write().attach_route_history(route_history);
        Self {
            map_state,
            selection,
            camera_ui_events,
            renderer,
            profile,
            own_uid,
            notification_settings,
            profile_store,
            protocol_worker,
            discovery,
            last_pli_broadcast_at: None,
            last_pli_origin: None,
            last_pli_location: None,
            pending_pli: BTreeMap::new(),
            pli_in_flight: BTreeMap::new(),
            next_pli_group_send_at: None,
            camera_stream_groups: Vec::new(),
            active_camera_stream: None,
            camera_offer_payload: None,
            last_camera_stream_announce_at: None,
            local_map_store,
            tak_objects_persistent,
            chat_history,
            last_known_location,
            profile_identity_refresh_dirty: false,
            profile_identity_updates: VecDeque::new(),
            local_restore: VecDeque::new(),
            local_restore_total: 0,
            local_restore_events: Vec::new(),
            local_restore_watermarks: Vec::new(),
            pending_feature_removals: BTreeMap::new(),
            feature_forwarder: None,
            tak_forwarder: None,
            connected_tak_servers: BTreeSet::new(),
            last_tak_pli_broadcast_at: BTreeMap::new(),
            removed_object_timestamps: BTreeMap::new(),
        }
    }

    pub(super) fn persist_chat_history(&self) {
        let chat = {
            let state = self.map_state.read();
            state.chat.read().clone()
        };
        self.chat_history.save(&chat);
    }

    pub(super) fn persist_chat_history_immediately(&self, read_uid: &str) {
        self.chat_history.mark_read_for_restore(read_uid);
        let chat = {
            let state = self.map_state.read();
            state.chat.read().clone()
        };
        self.chat_history.save_immediately(&chat);
    }

    pub fn set_feature_forwarder(&mut self, forwarder: crossbeam_channel::Sender<FeatureInput>) {
        self.feature_forwarder = Some(forwarder);
    }

    pub fn set_tak_forwarder(&mut self, forwarder: crossbeam_channel::Sender<TakOutboundMessage>) {
        self.tak_forwarder = Some(forwarder);
    }

    pub(crate) fn has_pending_display_scale_refresh(&self) -> bool {
        self.renderer
            .try_read()
            .is_none_or(|renderer| renderer.has_pending_display_scale_refresh())
    }

    pub(crate) fn render_display_scale_refresh_step(
        &mut self,
        map: &mut Map,
        limit: usize,
    ) -> Result<ControllerResult, MapError> {
        let map_state = self.map_state.clone();
        let Some(mut renderer) = self.renderer.try_write() else {
            return Ok(ControllerResult::unchanged());
        };
        let result = renderer.render_display_scale_refresh_step(map, &map_state, limit)?;
        Ok(ControllerResult {
            map_changed: result.map_changed,
            ui_changed: result.map_changed,
        })
    }

    pub fn request_profile_identity_refresh(&mut self) {
        self.profile_identity_refresh_dirty = true;
        self.profile_identity_updates.clear();
    }

    pub fn has_pending_profile_identity_refresh(&self) -> bool {
        self.profile_identity_refresh_dirty || !self.profile_identity_updates.is_empty()
    }

    pub fn refresh_profile_identity(&mut self) -> Option<ControllerResult> {
        if self.profile_identity_refresh_dirty {
            let (
                own_uid,
                own_callsign,
                notification_settings,
                tak_objects_persistent,
                marker_sizes,
                member_callsigns,
            ) = {
                let profile = self.profile.try_read()?;
                let member_callsigns = profile
                    .groups
                    .entries
                    .values()
                    .flat_map(|group| group.members.values())
                    .map(|member| (member.device_id.clone(), member.display_name.clone()))
                    .collect::<BTreeMap<_, _>>();
                (
                    profile.identity.device_id().to_owned(),
                    profile.identity.callsign.clone(),
                    profile.settings.notifications.clone(),
                    profile.settings.tak_objects_persistent,
                    profile.settings.marker_sizes,
                    member_callsigns,
                )
            };
            self.renderer.try_write()?.set_marker_sizes(marker_sizes);
            self.own_uid.clone_from(&own_uid);
            self.notification_settings = notification_settings;
            if self.tak_objects_persistent != tak_objects_persistent {
                self.tak_objects_persistent = tak_objects_persistent;
                if tak_objects_persistent {
                    let imported = self
                        .map_state
                        .read()
                        .object_info
                        .read()
                        .all()
                        .filter(|info| info.sender_uid.starts_with("tak:"))
                        .cloned()
                        .collect::<Vec<_>>();
                    for info in imported {
                        self.persist_info(&info);
                    }
                    for info in self
                        .local_restore
                        .iter()
                        .filter(|info| info.sender_uid.starts_with("tak:"))
                    {
                        self.persist_info(info);
                    }
                }
            }
            let state = self.map_state.read();
            let objects = state.object_info.read();
            self.profile_identity_updates = objects
                .all()
                .filter_map(|info| {
                    let (uid, current_callsign) = match &info.payload {
                        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => {
                            (&pli.uid, &pli.callsign)
                        }
                        MapObjectPayload::Feature(_) => return None,
                    };
                    let callsign = if uid == &own_uid {
                        Some(own_callsign.clone())
                    } else {
                        member_callsigns.get(uid).cloned()
                    }?;
                    (current_callsign != &callsign).then(|| (uid.clone(), callsign))
                })
                .collect();
            self.profile_identity_refresh_dirty = false;
        }

        let updates = self
            .profile_identity_updates
            .drain(..self.profile_identity_updates.len().min(8))
            .collect::<Vec<_>>();
        if updates.is_empty() {
            return Some(ControllerResult::unchanged());
        }

        let mut changed = false;
        {
            let state = self.map_state.read();
            let mut objects = state.object_info.write();
            let mut pli = state.pli.write();
            for (uid, callsign) in &updates {
                changed |= objects.update_callsign(uid, callsign);
                changed |= pli.update_callsign(uid, callsign);
            }
        }
        {
            let mut renderer = self.renderer.write();
            for (uid, callsign) in &updates {
                changed |= renderer.pli.set_callsign(uid, callsign);
            }
        }
        if changed {
            for (uid, _) in &updates {
                self.persist_object(uid);
            }
        }

        Some(ControllerResult {
            map_changed: changed,
            ui_changed: changed,
        })
    }
}
