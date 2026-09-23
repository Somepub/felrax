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

use crate::{
    diagnostics::{feature_kind, short_binary_id, short_id},
    envelope::{EnvelopeBuilder, builder},
    felrax_discovery::{DiscoveryPacket, discovery_packet},
    felrax_message::{
        ApplicationContent, ChatMessage, DiscoveryPayload, Feature, GroupMemberRole,
        GroupMemberStatus, GroupProtocol, MlsMessageKind, Pli, StreamAnnounce, StreamTransport,
        PliUpdate, WebRtcSignal, command::Cmd,
    },
    group::{
        self, GroupId, MemberStatus, discovery, display_group_id, mls,
        presence::DEFAULT_PRESENCE_TTL_SECS,
    },
    map::{
        LocalMapCheckpointStore, LocalMapStore, LocalPersistenceSnapshot, MapError, MapObjectInfo,
        MapObjectPayload,
        chat::ChatHistoryStore,
        pli::{PLI_REMOVE_AFTER_SECS, PliFreshness, PliLocationUpdate},
        renderer::{FeatureSource, RenderEvent, RenderReceiver as _, RendererHandle},
        state::MapStateHandle,
    },
    network::{
        bus::{NetworkBus, PublishObserver, PublishPolicy, PublishUpdateKind},
        protocol_worker::{GroupMessageWorkerHandle, OutboundGroupMessage, OutboundObjectUpdate},
        publish,
    },
    platform::gps::{GpsLocation, GpsOrigin, LastKnownLocationStore},
    profile::{Identity, ProfileHandle, ProfileStoreHandle, uid_for_public_key},
    time::now_ts,
};
pub use camera::{CameraInput, CameraReceiver};
pub use chat::{ChatInput, ChatReceiver};
pub use feature::FeatureReceiver;
use galileo::Map;
pub use gps::GpsReceiver;
use helpers::{
    command_log_summary, command_object_id, command_publish_policy, prepare_local_restore,
};
pub use input::{FeatureInput, InputEvent, InputReceiver, InteractionInput, MaintenanceInput};
pub use network::GroupApplicationReceiver;
pub(crate) use persistence::RestoredMapObject;
use prost::Message as _;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

const REMOVE_BATCH_MAX_IDS: usize = 1;
const PLI_GROUP_SPACING: web_time::Duration = web_time::Duration::from_millis(300);
const ROUTE_HISTORY_BATCH_SIZE: usize = 32;
const ROUTE_HISTORY_BATCH_INTERVAL_SECS: u64 = 15;
const ROUTE_HISTORY_PENDING_LIMIT: usize = 30_000;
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
    },
    WebRtcSignal {
        group_id: GroupId,
        signal: WebRtcSignal,
    },
}

pub struct MapController {
    pub map_state: MapStateHandle,
    pub renderer: RendererHandle,
    pub profile: ProfileHandle,
    profile_store: ProfileStoreHandle,
    protocol_worker: GroupMessageWorkerHandle,
    discovery: group::discovery::DiscoveryServiceHandle,
    last_pli_broadcast_at: Option<u64>,
    last_pli_origin: Option<GpsOrigin>,
    last_pli_location: Option<GpsLocation>,
    pending_pli: BTreeMap<GroupId, GpsLocation>,
    pending_route_history: VecDeque<PliUpdate>,
    last_route_history_batch_at: Option<u64>,
    pli_in_flight: BTreeMap<GroupId, GpsLocation>,
    next_pli_group_send_at: Option<web_time::Instant>,
    camera_stream_groups: Vec<GroupId>,
    local_map_store: LocalMapStore,
    chat_history: ChatHistoryStore,
    last_known_location: LastKnownLocationStore,
    local_restore: VecDeque<MapObjectInfo>,
    local_restore_total: usize,
    local_restore_events: Vec<RestoredMapObject>,
    local_restore_watermarks: Vec<(GroupId, String, u64)>,
    pending_feature_removals: BTreeMap<GroupId, BTreeSet<String>>,
    feature_forwarder: Option<crossbeam_channel::Sender<FeatureInput>>,
    tak_forwarder: Option<crossbeam_channel::Sender<String>>,
    last_tak_pli_broadcast_at: Option<u64>,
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
        let local_map_store =
            LocalMapStore::open(profile_store.data_dir(), profile_store.is_persistent());
        let chat_history =
            ChatHistoryStore::open(profile_store.data_dir(), profile_store.is_persistent());
        let map_state = MapStateHandle::default();
        let route_history = crate::map::route::RouteHistoryStore::open(
            profile_store.data_dir(),
            profile_store.is_persistent(),
            map_state.read().routes.clone(),
        );
        {
            let state = map_state.read();
            let mut routes = state.routes.write();
            route_history.restore(&mut routes);
        }
        map_state.write().attach_route_history(route_history);
        chat_history.restore(&mut map_state.read().chat.write());
        let pending_route_history = {
            let state = map_state.read();
            let mut samples = state
                .routes
                .read()
                .tracks()
                .flat_map(|track| {
                    track
                        .raw_points()
                        .iter()
                        .filter(|point| point.source == crate::map::RoutePointSource::Local)
                        .map(|point| PliUpdate {
                            latitude_e7: builder::coordinate_e7(point.latitude),
                            longitude_e7: builder::coordinate_e7(point.longitude),
                            ts: point.timestamp,
                            callsign: track.callsign.clone(),
                            accuracy_m: point.accuracy,
                            speed_mps: point.speed_mps,
                            provider: point.provider.label().to_owned(),
                            elapsed_realtime_ns: point.elapsed_realtime_ns.unwrap_or_default(),
                        })
                })
                .collect::<Vec<_>>();
            samples.sort_by_key(|point| point.ts);
            samples.truncate(ROUTE_HISTORY_PENDING_LIMIT);
            samples.into()
        };
        Self {
            map_state,
            renderer: RendererHandle::default(),
            profile,
            profile_store,
            protocol_worker,
            discovery,
            last_pli_broadcast_at: None,
            last_pli_origin: None,
            last_pli_location: None,
            pending_pli: BTreeMap::new(),
            pending_route_history,
            last_route_history_batch_at: None,
            pli_in_flight: BTreeMap::new(),
            next_pli_group_send_at: None,
            camera_stream_groups: Vec::new(),
            local_map_store,
            chat_history,
            last_known_location,
            local_restore: VecDeque::new(),
            local_restore_total: 0,
            local_restore_events: Vec::new(),
            local_restore_watermarks: Vec::new(),
            pending_feature_removals: BTreeMap::new(),
            feature_forwarder: None,
            tak_forwarder: None,
            last_tak_pli_broadcast_at: None,
        }
    }

    pub(super) fn persist_chat_history(&self) {
        let chat = {
            let state = self.map_state.read();
            state.chat.read().clone()
        };
        self.chat_history.save(&chat);
    }

    pub fn set_feature_forwarder(&mut self, forwarder: crossbeam_channel::Sender<FeatureInput>) {
        self.feature_forwarder = Some(forwarder);
    }

    pub fn set_tak_forwarder(&mut self, forwarder: crossbeam_channel::Sender<String>) {
        self.tak_forwarder = Some(forwarder);
    }

    pub fn refresh_profile_identity(&mut self) -> ControllerResult {
        let (own_uid, own_callsign, member_callsigns) = {
            let profile = self.profile.read();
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
                member_callsigns,
            )
        };
        let updates = {
            let state = self.map_state.read();
            let objects = state.object_info.read();
            objects
                .all()
                .filter_map(|info| {
                    let uid = match &info.payload {
                        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => &pli.uid,
                        MapObjectPayload::Feature(_) => return None,
                    };
                    let callsign = if uid == &own_uid {
                        Some(own_callsign.clone())
                    } else {
                        member_callsigns.get(uid).cloned()
                    }?;
                    Some((uid.clone(), callsign))
                })
                .collect::<Vec<_>>()
        };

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

        ControllerResult {
            map_changed: changed,
            ui_changed: changed,
        }
    }
}
