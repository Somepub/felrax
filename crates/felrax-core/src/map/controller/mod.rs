mod camera;
mod chat;
mod feature;
mod gps;
mod input;
mod network;

use crate::{
    diagnostics::{feature_kind, short_binary_id, short_id},
    envelope::{EnvelopeBuilder, builder},
    felrax_discovery::{DiscoveryPacket, discovery_packet},
    felrax_message::{
        ApplicationContent, ChatMessage, DiscoveryPayload, Feature, GroupMemberRole,
        GroupMemberStatus, GroupProtocol, MlsMessageKind, StreamAnnounce, StreamTransport,
        WebRtcSignal, command::Cmd,
    },
    group::{
        self, GroupId, MemberStatus, discovery, display_group_id, mls,
        presence::DEFAULT_PRESENCE_TTL_SECS,
    },
    map::{
        LocalMapStore, LocalPersistenceSnapshot, MapError, MapObjectInfo, MapObjectPayload,
        pli::{PliFreshness, PliLocationUpdate},
        renderer::{FeatureSource, RenderEvent, RenderReceiver as _, RendererHandle},
        state::MapStateHandle,
    },
    network::{
        bus::{PublishObserver, PublishPolicy, PublishUpdateKind},
        group_worker::{GroupMessageWorkerHandle, OutboundGroupMessage, OutboundObjectUpdate},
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
pub use input::{FeatureInput, InputEvent, InputReceiver, InteractionInput, MaintenanceInput};
pub use network::NetworkApplicationReceiver;
use prost::Message as _;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const REMOVE_BATCH_MAX_IDS: usize = 3;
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
    group_worker: GroupMessageWorkerHandle,
    last_pli_broadcast_at: Option<u64>,
    last_pli_origin: Option<GpsOrigin>,
    last_pli_location: Option<GpsLocation>,
    pending_pli: BTreeMap<GroupId, GpsLocation>,
    pli_in_flight: BTreeMap<GroupId, GpsLocation>,
    next_pli_group_send_at: Option<web_time::Instant>,
    camera_stream_groups: Vec<GroupId>,
    local_map_store: LocalMapStore,
    last_known_location: LastKnownLocationStore,
    local_restore: VecDeque<MapObjectInfo>,
    local_restore_total: usize,
    pending_feature_removals: BTreeMap<GroupId, BTreeSet<String>>,
    feature_forwarder: Option<crossbeam_channel::Sender<FeatureInput>>,
}

impl MapController {
    pub fn new(profile_store: ProfileStoreHandle, group_worker: GroupMessageWorkerHandle) -> Self {
        let last_known_location =
            LastKnownLocationStore::open(profile_store.data_dir(), profile_store.is_persistent());
        Self::new_with_last_known_location(profile_store, group_worker, last_known_location)
    }

    pub fn new_with_last_known_location(
        profile_store: ProfileStoreHandle,
        group_worker: GroupMessageWorkerHandle,
        last_known_location: LastKnownLocationStore,
    ) -> Self {
        let profile = profile_store.profile();
        let local_map_store =
            LocalMapStore::open(profile_store.data_dir(), profile_store.is_persistent());
        Self {
            map_state: MapStateHandle::default(),
            renderer: RendererHandle::default(),
            profile,
            profile_store,
            group_worker,
            last_pli_broadcast_at: None,
            last_pli_origin: None,
            last_pli_location: None,
            pending_pli: BTreeMap::new(),
            pli_in_flight: BTreeMap::new(),
            next_pli_group_send_at: None,
            camera_stream_groups: Vec::new(),
            local_map_store,
            last_known_location,
            local_restore: VecDeque::new(),
            local_restore_total: 0,
            pending_feature_removals: BTreeMap::new(),
            feature_forwarder: None,
        }
    }

    pub fn set_feature_forwarder(&mut self, forwarder: crossbeam_channel::Sender<FeatureInput>) {
        self.feature_forwarder = Some(forwarder);
    }

    fn observe_group_member_activity(
        &self,
        group_id: GroupId,
        device_id: &str,
        signing_public_key: [u8; 32],
        seen_at: u64,
    ) -> Option<bool> {
        let member_state = self
            .profile
            .read()
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
            .and_then(|group| group.members.get(device_id))
            .map(|member| (member.status, member.signing_public_key))?;

        if member_state.1 != signing_public_key || member_state.0 == MemberStatus::Revoked {
            return None;
        }

        if member_state.0 == MemberStatus::Active {
            if let Some(member) = self
                .profile
                .write()
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
                .and_then(|group| group.members.get_mut(device_id))
            {
                member.last_seen = Some(seen_at);
            }
            return Some(false);
        }

        let invite_id = self.profile_store.edit(|profile| {
            let member = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
                .and_then(|group| group.members.get_mut(device_id))?;
            if member.status != MemberStatus::Pending
                || member.signing_public_key != signing_public_key
            {
                return None;
            }
            let invite_id = member.invite_id.take();
            member.status = MemberStatus::Active;
            member.revoked_at = None;
            member.last_seen = Some(seen_at);
            Some(invite_id)
        })?;

        if let Some(invite_id) = invite_id {
            discovery::complete_outbound_invite(&invite_id);
        }
        log::info!(
            "Activated accepted group member group={} device={}",
            display_group_id(group_id),
            device_id
        );
        Some(true)
    }

    fn pli_report_due(&mut self, location: &GpsLocation) -> bool {
        self.pli_should_report(location)
    }

    fn mark_pli_completed(&mut self, location: &GpsLocation) {
        let now = now_ts().seconds.max(0) as u64;
        self.last_pli_broadcast_at = Some(now);
        self.last_pli_origin = Some(location.origin);
        self.last_pli_location = Some(location.clone());
        self.map_state
            .read()
            .location_report
            .write()
            .last_pli_sent_at = Some(now);
    }

    fn pli_should_report(&self, location: &GpsLocation) -> bool {
        let (enabled, interval, movement_threshold, max_silence) = {
            let profile = self.profile.read();
            let manual = location.origin == GpsOrigin::Manual;
            (
                (manual || profile.settings.location_enabled)
                    && !profile.groups.active_location_groups().is_empty(),
                profile.settings.location_interval_seconds() as u64,
                profile.settings.location_movement_threshold_meters(),
                profile.settings.location_max_silence_seconds(),
            )
        };

        if !enabled {
            return false;
        }

        let now = now_ts().seconds.max(0) as u64;
        if self.last_pli_origin != Some(location.origin) {
            return true;
        }
        let Some(last_at) = self.last_pli_broadcast_at else {
            return true;
        };
        let elapsed = now.saturating_sub(last_at);
        if elapsed < interval {
            return false;
        }
        if elapsed >= max_silence {
            return true;
        }
        let Some(previous) = self.last_pli_location.as_ref() else {
            return true;
        };
        if location.origin == GpsOrigin::Manual {
            return previous.latitude != location.latitude
                || previous.longitude != location.longitude;
        }
        let accuracy_threshold = (previous.accuracy.min(location.accuracy) * 0.35).clamp(0.0, 5.0);
        distance_meters(previous, location) >= movement_threshold.max(accuracy_threshold)
    }

    fn pli_refresh_due(&self, location: &GpsLocation) -> bool {
        self.pli_should_report(location)
    }

    pub(crate) fn pli_skip_reason(&self, location: &GpsLocation) -> &'static str {
        let profile = self.profile.read();
        if location.origin != GpsOrigin::Manual && !profile.settings.location_enabled {
            return "location disabled";
        }
        if profile.groups.active_location_groups().is_empty() {
            return "no active location groups";
        }
        let now = now_ts().seconds.max(0) as u64;
        let interval = profile.settings.location_interval_seconds() as u64;
        if self.last_pli_origin == Some(location.origin)
            && self
                .last_pli_broadcast_at
                .is_some_and(|last| now.saturating_sub(last) < interval)
        {
            return "report interval not reached";
        }
        if profile.settings.location_smart_movement {
            return "movement below threshold";
        }
        "waiting for PLI worker"
    }

    pub fn initialize(&mut self, map: &mut Map) -> Result<(), MapError> {
        self.renderer
            .write()
            .render(map, &self.map_state, RenderEvent::InitLayers)?;

        if let Some(location) = self.last_known_location.location() {
            let state = self.map_state.read();
            *state.current_gps.write() = Some(location.clone());
            state.set_current_gps_cached(true);
            drop(state);
            self.renderer.write().render(
                map,
                &self.map_state,
                RenderEvent::SelfLocation(location.clone()),
            )?;
            log::debug!(
                "Restored last-known self location for display timestamp={} (stale until live fix)",
                location.timestamp
            );
        }

        Ok(())
    }

    pub fn has_local_restore(&self) -> bool {
        !self.local_restore.is_empty()
    }

    pub fn flush_local_store(&self) {
        self.local_map_store.poll_flush();
    }

    pub fn poll_local_restore(&mut self) {
        let Some(objects) = self.local_map_store.take_restored_objects() else {
            return;
        };
        let own_uid = self.profile.read().identity.uid.clone();
        self.local_restore =
            prepare_local_restore(objects, &self.local_map_store, own_uid.as_str());
        self.local_restore_total = self.local_restore.len();
    }

    pub fn local_restore_remaining(&self) -> usize {
        self.local_restore.len()
    }

    pub fn local_restore_total(&self) -> usize {
        self.local_restore_total
    }

    pub fn local_persistence_snapshot(&self) -> LocalPersistenceSnapshot {
        self.local_map_store.persistence_snapshot()
    }

    pub fn restore_local_page(
        &mut self,
        map: &mut Map,
        limit: usize,
        max_duration: web_time::Duration,
    ) -> Result<ControllerResult, MapError> {
        let mut restored = 0;
        let started = web_time::Instant::now();
        for _ in 0..limit {
            let Some(info) = self.local_restore.pop_front() else {
                break;
            };
            self.restore_local_object(map, info)?;
            restored += 1;
            if started.elapsed() >= max_duration {
                break;
            }
        }
        Ok(ControllerResult {
            map_changed: restored > 0,
            ui_changed: restored > 0,
        })
    }

    fn restore_local_object(&mut self, map: &mut Map, info: MapObjectInfo) -> Result<(), MapError> {
        let kind = match &info.payload {
            MapObjectPayload::Feature(feature) => feature_kind(feature),
            MapObjectPayload::Pli(_) => "pli",
            MapObjectPayload::SelfMarker(_) => "self-marker",
        };
        let groups = {
            let profile = self.profile.read();
            info.groups
                .iter()
                .filter_map(|id| profile.groups.name_for_id(*id))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match &info.payload {
            MapObjectPayload::Feature(feature) => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::AddFeature {
                        feature: feature.clone(),
                        source: FeatureSource::Remote,
                    },
                )?;
            }
            MapObjectPayload::Pli(pli) => {
                let Some(position) = pli.pos.as_ref() else {
                    self.local_map_store.remove(&info.object_id);
                    return Ok(());
                };
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::PliLocation(PliLocationUpdate {
                        uid: pli.uid.clone(),
                        callsign: pli.callsign.clone(),
                        lat: position.lat,
                        lon: position.lon,
                        ts: pli.ts,
                        received_at: info.last_report_at(),
                    }),
                )?;
            }
            MapObjectPayload::SelfMarker(_) => return Ok(()),
        }
        log::debug!(
            "Map object restored source=local-storage kind={} object={} sender={} groups=[{}]",
            kind,
            short_id(&info.object_id),
            short_id(&info.sender_uid),
            groups
        );
        self.map_state.read().object_info.write().upsert(info);
        Ok(())
    }

    fn mirror_object(
        &mut self,
        map: &mut Map,
        info: MapObjectInfo,
    ) -> Result<ControllerResult, MapError> {
        let uid = info.object_id.clone();
        let stale_transient = {
            let state = self.map_state.read();
            let objects = state.object_info.read();
            objects.get(&uid).is_some_and(|existing| {
                matches!(
                    (&existing.payload, &info.payload),
                    (
                        MapObjectPayload::Pli(_) | MapObjectPayload::SelfMarker(_),
                        MapObjectPayload::Pli(_) | MapObjectPayload::SelfMarker(_)
                    )
                ) && existing.updated_at > info.updated_at
            })
        };
        if stale_transient {
            return Ok(ControllerResult::unchanged());
        }
        let render = match &info.payload {
            MapObjectPayload::Feature(feature) => self.renderer.write().render(
                map,
                &self.map_state,
                RenderEvent::AddFeature {
                    feature: feature.clone(),
                    source: FeatureSource::Remote,
                },
            )?,
            MapObjectPayload::Pli(pli) => {
                let Some(position) = pli.pos.as_ref() else {
                    return Ok(ControllerResult::unchanged());
                };
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::PliLocation(PliLocationUpdate {
                        uid: uid.clone(),
                        callsign: pli.callsign.clone(),
                        lat: position.lat,
                        lon: position.lon,
                        ts: pli.ts,
                        received_at: info.last_report_at(),
                    }),
                )?
            }
            MapObjectPayload::SelfMarker(pli) => {
                let Some(position) = pli.pos.as_ref() else {
                    return Ok(ControllerResult::unchanged());
                };
                let stale_pli = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::RemovePli { uid: uid.clone() },
                )?;
                let origin = self
                    .map_state
                    .read()
                    .current_gps
                    .read()
                    .as_ref()
                    .map(|gps| gps.origin)
                    .unwrap_or_default();
                let gps = GpsLocation {
                    latitude: position.lat,
                    longitude: position.lon,
                    timestamp: pli.ts,
                    origin,
                    ..GpsLocation::default()
                };
                *self.map_state.read().current_gps.write() = Some(gps.clone());
                let self_marker = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SelfLocation(gps),
                )?;
                crate::map::renderer::RenderResult {
                    map_changed: stale_pli.map_changed || self_marker.map_changed,
                }
            }
        };
        self.map_state.read().object_info.write().upsert(info);
        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: true,
        })
    }

    fn remove_mirrored_object(
        &mut self,
        map: &mut Map,
        uid: String,
    ) -> Result<ControllerResult, MapError> {
        let payload = self
            .map_state
            .read()
            .object_info
            .read()
            .get(&uid)
            .map(|info| info.payload.clone());
        let render = match payload {
            Some(MapObjectPayload::Feature(_)) => self.renderer.write().render(
                map,
                &self.map_state,
                RenderEvent::RemoveFeature { uid: uid.clone() },
            )?,
            Some(MapObjectPayload::Pli(_)) | Some(MapObjectPayload::SelfMarker(_)) | None => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::RemovePli { uid: uid.clone() },
                )?
            }
        };
        self.map_state.read().object_info.write().remove(&uid);
        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: true,
        })
    }

    fn persist_object(&self, uid: &str) {
        if let Some(info) = self.map_state.read().object_info.read().get(uid).cloned() {
            if info.owner_plugin_id.is_some() && !info.plugin_persistent {
                self.local_map_store.remove(uid);
            } else {
                self.local_map_store.upsert(info);
            }
        }
    }

    fn remove_persisted_object(&self, uid: &str) {
        self.local_map_store.remove(uid);
    }

    fn discard_pending_local(&mut self, uid: &str) {
        self.local_restore.retain(|info| info.object_id != uid);
    }

    pub fn tick_pli(&mut self, map: &mut Map) -> Result<ControllerResult, MapError> {
        let render = self
            .renderer
            .write()
            .render(map, &self.map_state, RenderEvent::TickPli)?;
        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: render.map_changed,
        })
    }

    pub fn tick_location(&mut self, map: &mut Map) -> Result<ControllerResult, MapError> {
        if self.map_state.read().is_current_gps_cached() {
            return Ok(ControllerResult::unchanged());
        }
        let location = self.map_state.read().current_gps.read().clone();
        if let Some(mut location) = location
            && self.pli_refresh_due(&location)
        {
            if location.origin == GpsOrigin::Manual {
                location.timestamp = now_ts().seconds.max(0) as u64;
            }
            return GpsReceiver::receive_gps(self, map, location);
        }
        Ok(ControllerResult::unchanged())
    }

    pub fn get_map_state(&self) -> &MapStateHandle {
        &self.map_state
    }

    pub fn broadcast_feature_added(&self, feature: Feature) {
        let groups = self.profile.read().groups.active_send_groups();
        self.broadcast_feature_added_to(feature, &groups);
    }

    pub fn broadcast_feature_added_to(&self, feature: Feature, groups: &[GroupId]) -> usize {
        self.broadcast_to(groups, |identity, group, sequence| {
            EnvelopeBuilder::add_feature_command(identity, group, sequence, feature.clone())
        })
    }

    fn publish_feature_added_to(
        &self,
        feature: Feature,
        groups: &[GroupId],
        publication: &PublishObserver,
    ) -> usize {
        self.broadcast_to_tracked(groups, Some(publication), |identity, group, sequence| {
            EnvelopeBuilder::add_feature_command(identity, group, sequence, feature.clone())
        })
    }

    fn defer_feature_removed_to(&mut self, uid: String, groups: &[GroupId]) {
        for group in groups {
            self.pending_feature_removals
                .entry(*group)
                .or_default()
                .insert(uid.clone());
        }
    }

    pub(crate) fn flush_deferred_network(&mut self) -> usize {
        let pending = std::mem::take(&mut self.pending_feature_removals);
        let object_count = pending
            .values()
            .flat_map(|uids| uids.iter())
            .collect::<BTreeSet<_>>()
            .len();
        if object_count == 0 {
            return 0;
        }

        let started = web_time::Instant::now();
        let group_count = pending.len();
        let mut envelopes = 0;
        for (group, uids) in pending {
            let uids = uids.into_iter().collect::<Vec<_>>();
            for chunk in uids.chunks(REMOVE_BATCH_MAX_IDS) {
                let sent = self.broadcast_to(&[group], |identity, group, sequence| {
                    EnvelopeBuilder::remove_features_command(
                        identity,
                        group,
                        sequence,
                        chunk.to_vec(),
                    )
                });
                envelopes += usize::from(sent > 0);
            }
        }
        log::trace!(
            "APP TX deferred remove objects={} groups={} envelopes={} elapsed={}ms",
            object_count,
            group_count,
            envelopes,
            started.elapsed().as_millis()
        );
        envelopes
    }

    pub(crate) fn observe_outbound_completed(
        &self,
        updates: &[OutboundObjectUpdate],
    ) -> ControllerResult {
        let mut changed = BTreeSet::new();
        {
            let state = self.map_state.read();
            let mut objects = state.object_info.write();
            for update in updates {
                if objects.get(&update.object_id).is_some() {
                    objects.add_groups(
                        &update.object_id,
                        &[update.group_id],
                        update.envelope_bytes,
                    );
                    changed.insert(update.object_id.clone());
                }
            }
        }
        for object_id in &changed {
            self.persist_object(object_id);
        }
        ControllerResult {
            map_changed: false,
            ui_changed: !changed.is_empty(),
        }
    }

    pub(crate) fn observe_pli_completed(
        &mut self,
        group_id: GroupId,
        success: bool,
    ) -> ControllerResult {
        let Some(location) = self.pli_in_flight.remove(&group_id) else {
            return ControllerResult::unchanged();
        };
        if success {
            self.mark_pli_completed(&location);
            log::debug!("PLI completed group=\"{}\"", display_group_id(group_id));
        } else {
            let now = now_ts().seconds.max(0) as u64;
            {
                let map_state = self.map_state.read();
                let mut report = map_state.location_report.write();
                report.last_pli_failed_at = Some(now);
                report.last_pli_error = Some("publish failed".to_owned());
            }
            self.pending_pli.insert(group_id, location);
            self.next_pli_group_send_at =
                Some(web_time::Instant::now() + web_time::Duration::from_secs(1));
            log::warn!(
                "PLI send failed; scheduled retry group=\"{}\"",
                display_group_id(group_id)
            );
        }
        ControllerResult {
            map_changed: false,
            ui_changed: true,
        }
    }

    pub fn queue_pli(&mut self, gps: &GpsLocation) {
        if self.profile_store.is_hosted_view() {
            return;
        }
        let groups = self
            .profile
            .read()
            .groups
            .active_location_groups()
            .into_iter()
            .map(|group| group.id)
            .collect::<Vec<_>>();
        let count = groups.len();
        for group in groups {
            self.pending_pli.insert(group, gps.clone());
        }
        if count > 0 && self.next_pli_group_send_at.is_none() {
            self.next_pli_group_send_at = Some(web_time::Instant::now());
        }
    }

    pub fn pli_send_due(&self) -> bool {
        !self.pending_pli.is_empty()
            && self
                .next_pli_group_send_at
                .is_none_or(|deadline| web_time::Instant::now() >= deadline)
    }

    pub fn flush_pending_pli(&mut self) -> usize {
        if self.pending_pli.is_empty() || !self.pli_send_due() {
            return 0;
        }
        let Some((&group, gps)) = self.pending_pli.first_key_value() else {
            self.next_pli_group_send_at = None;
            return 0;
        };
        if self.pli_in_flight.contains_key(&group) {
            self.next_pli_group_send_at = Some(web_time::Instant::now() + PLI_GROUP_SPACING);
            return 0;
        }
        let (_, queued) = self.broadcast_to_tracked_status_kind(
            &[group],
            None,
            true,
            |identity, group, sequence| {
                EnvelopeBuilder::pli_command(identity, group, sequence, &gps)
            },
        );
        if queued {
            let Some((group, gps)) = self.pending_pli.pop_first() else {
                self.next_pli_group_send_at = None;
                return 0;
            };
            self.pli_in_flight.insert(group, gps);
        } else {
            self.next_pli_group_send_at =
                Some(web_time::Instant::now() + web_time::Duration::from_secs(1));
            return 0;
        }
        self.next_pli_group_send_at = if self.pending_pli.is_empty() {
            None
        } else {
            Some(web_time::Instant::now() + PLI_GROUP_SPACING)
        };
        0
    }

    pub fn broadcast_stream_announce_to(
        &self,
        uid: &str,
        transport: StreamTransport,
        is_active: bool,
        groups: &[GroupId],
    ) {
        self.broadcast_to(&groups, |identity, group, sequence| {
            let stream = StreamAnnounce {
                stream_uid: uid.to_string(),
                active: is_active,
                transport: transport as i32,
                stream_url: String::new(),
                multicast_group: if transport == StreamTransport::RtpUdp {
                    "239.255.42.99".to_string()
                } else {
                    String::new()
                },
                rtp_port: if transport == StreamTransport::RtpUdp {
                    5004
                } else {
                    0
                },
                sender_ip: String::new(),
            };

            EnvelopeBuilder::stream_announce_command(identity, group, sequence, stream)
        });
    }

    pub fn broadcast_chat_message(&self, to_uid: String, text: String, message_uid: String) {
        let groups = self.profile.read().groups.active_send_groups();
        self.broadcast_to(&groups, |identity, group, sequence| {
            EnvelopeBuilder::chat_message_command(
                identity,
                group,
                sequence,
                ChatMessage {
                    uid: message_uid.clone(),
                    recipient_uid: to_uid.clone(),
                    message: text.clone(),
                },
            )
        });
    }

    pub fn broadcast_to<F>(&self, groups: &[GroupId], build: F) -> usize
    where
        F: FnMut(&Identity, GroupId, u64) -> ApplicationContent,
    {
        self.broadcast_to_tracked(groups, None, build)
    }

    fn broadcast_to_tracked<F>(
        &self,
        groups: &[GroupId],
        publication: Option<&PublishObserver>,
        build: F,
    ) -> usize
    where
        F: FnMut(&Identity, GroupId, u64) -> ApplicationContent,
    {
        self.broadcast_to_tracked_status_kind(groups, publication, false, build)
            .0
    }

    fn broadcast_to_tracked_status_kind<F>(
        &self,
        groups: &[GroupId],
        publication: Option<&PublishObserver>,
        is_pli: bool,
        mut build: F,
    ) -> (usize, bool)
    where
        F: FnMut(&Identity, GroupId, u64) -> ApplicationContent,
    {
        if self.profile_store.is_hosted_view() {
            return (0, false);
        }
        let profile = self.profile.read();
        let destinations = groups
            .iter()
            .filter_map(|group_id| {
                profile.groups.send_group(*group_id).map(|group| {
                    (
                        group.id,
                        group.name.clone(),
                        group.key_epoch,
                        group.protocol,
                    )
                })
            })
            .collect::<Vec<_>>();
        let identity = profile.identity.clone();
        drop(profile);

        let outbound = destinations
            .into_iter()
            .map(|(group, group_name, epoch, protocol)| {
                let content = build(&identity, group, 0);
                let summary = command_log_summary(&content);
                let object_id = command_object_id(&content, &identity.uid);
                let policy = command_publish_policy(&content, group);
                (
                    group, group_name, epoch, protocol, summary, object_id, policy, content,
                )
            })
            .collect::<Vec<_>>();
        if outbound.is_empty() {
            return (0, false);
        }
        let messages = outbound
            .into_iter()
            .map(
                |(group_id, group_name, epoch, protocol, summary, object_id, policy, content)| {
                    OutboundGroupMessage {
                        group_id,
                        group_name,
                        protocol,
                        epoch,
                        summary,
                        content,
                        policy,
                        publication: publication.cloned(),
                        object_id,
                        is_pli,
                    }
                },
            )
            .collect::<Vec<_>>();
        let queued = messages.len();
        if self.group_worker.submit_group_messages(messages) {
            log::trace!("APP TX queued MLS batch groups={queued}");
            (0, true)
        } else {
            if let Some(publication) = publication {
                for group in groups {
                    publication.update(
                        *group,
                        PublishUpdateKind::Failed {
                            reason: "group-message worker queue is unavailable".to_owned(),
                        },
                    );
                }
            }
            (0, false)
        }
    }

    fn receive_discovery(
        &mut self,
        payload: &DiscoveryPayload,
    ) -> Result<ControllerResult, MapError> {
        let packet = match DiscoveryPacket::decode(payload.packet.as_slice()) {
            Ok(packet) => packet,

            Err(error) => {
                log::warn!("Dropping malformed discovery packet: {}", error);

                return Ok(ControllerResult::unchanged());
            }
        };

        if packet.version != 1 {
            log::warn!(
                "Dropping unsupported discovery packet version={}",
                packet.version
            );

            return Ok(ControllerResult::unchanged());
        }

        let Some(body) = packet.body else {
            return Ok(ControllerResult::unchanged());
        };

        match body {
            discovery_packet::Body::KeyPackageRequest(request) => {
                let now = now_ts().seconds.max(0) as u64;
                match discovery::key_package_response(&self.profile_store, &request, now) {
                    Ok(Some(response)) => {
                        log::trace!(
                            "Answering targeted MLS key-package request requester={}",
                            short_binary_id(&request.requester_signing_public_key)
                        );
                        discovery::publish_packet(discovery_packet::Body::KeyPackageResponse(
                            response,
                        ));
                    }
                    Ok(None) => {}
                    Err(error) => {
                        log::warn!("Unable to create MLS key-package response: {error}");
                    }
                }
                Ok(ControllerResult::unchanged())
            }

            discovery_packet::Body::KeyPackageResponse(response) => {
                let now = now_ts().seconds.max(0) as u64;
                let Some(pending) = discovery::take_key_package_response(&response, now) else {
                    return Ok(ControllerResult::unchanged());
                };

                let result = self.profile_store.edit(|profile| {
                    let group = profile
                        .groups
                        .entries
                        .values()
                        .find(|group| group.id == pending.group_id)
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("group no longer exists"))?;
                    let local_member = group
                        .members
                        .get(profile.identity.device_id())
                        .ok_or_else(|| anyhow::anyhow!("local member metadata is missing"))?;
                    if !local_member.role.can_manage_members() {
                        anyhow::bail!("local member cannot invite group members");
                    }

                    let bundle = mls::prepare_add_member(
                        &mut profile.identity,
                        group.id,
                        &response.key_package,
                        &pending.device.device_id,
                    )?;
                    let state = mls::apply_pending_commit(&mut profile.identity, group.id)?;
                    let welcome = bundle
                        .welcomes
                        .first()
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("MLS add produced no Welcome"))?;
                    let invite_id = uuid::Uuid::new_v4().to_string();
                    let invited_member = group::GroupMember {
                        device_id: pending.device.device_id.clone(),
                        display_name: pending.device.display_name.clone(),
                        signing_public_key: pending.device.signing_public_key,
                        encryption_public_key: pending.device.encryption_public_key,
                        role: group::MemberRole::Member,
                        status: group::MemberStatus::Pending,
                        joined_at: now,
                        invite_id: Some(invite_id.clone()),
                        revoked_at: None,
                        last_seen: None,
                    };
                    let (group_name, owner_device_id, members) = {
                        let group = profile
                            .groups
                            .entries
                            .values_mut()
                            .find(|group| group.id == pending.group_id)
                            .ok_or_else(|| anyhow::anyhow!("group no longer exists"))?;
                        group.key_epoch = state.epoch;
                        group.add_or_update_member(invited_member);
                        (
                            group.name.clone(),
                            group.owner_device_id.clone(),
                            group.members.clone(),
                        )
                    };
                    let mut invite = discovery::NearbyInviteRequest {
                        request_id: invite_id.clone(),
                        invite_id,
                        discovery_id: pending.device.discovery_id,
                        group_id: group.id,
                        welcome,
                        group_name,
                        owner_device_id,
                        members,
                        sender_device_id: String::new(),
                        sender_signing_public_key: [0; 32],
                        target_signing_public_key: pending.device.signing_public_key,
                        expires_at: now.saturating_add(600),
                        protocol: group.protocol,
                        static_key_packages: Vec::new(),
                        signature: Vec::new(),
                    };
                    invite.sign(&profile.identity);
                    anyhow::Ok((bundle, invite))
                });

                match result {
                    Ok((bundle, invite)) => {
                        publish(EnvelopeBuilder::mls(
                            pending.group_id,
                            MlsMessageKind::MlsCommit,
                            bundle.epoch,
                            bundle.commit,
                        ));
                        discovery::start_outbound_invite(invite);
                        log::debug!(
                            "Started MLS invite group={} device={}",
                            display_group_id(pending.group_id),
                            pending.device.device_id
                        );
                    }
                    Err(error) => {
                        log::warn!(
                            "Unable to prepare MLS invite after key-package response: {error}"
                        );
                    }
                }

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            discovery_packet::Body::InviteDecision(decision) => {
                let now = now_ts().seconds.max(0) as u64;
                if !discovery::verify_invite_decision(&decision, now) {
                    log::warn!("Dropping invalid or expired invite decision");
                    return Ok(ControllerResult::unchanged());
                }
                let Some(group_id) = group::decode_group_id(&decision.group_id) else {
                    return Ok(ControllerResult::unchanged());
                };
                let Some(invite_id) = discovery::invite_decision_id(&decision) else {
                    return Ok(ControllerResult::unchanged());
                };
                discovery::complete_outbound_invite(&invite_id);
                let Some(device_id) = discovery::invite_decision_device_id(&decision) else {
                    return Ok(ControllerResult::unchanged());
                };
                let transition = self.profile_store.edit(|profile| {
                    let local_device_id = profile.identity.device_id().to_owned();
                    let Some(existing) = profile
                        .groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                    else {
                        return None;
                    };
                    let local_is_owner = existing.owner_device_id == local_device_id;
                    let Some(member) = existing.members.get_mut(&device_id) else {
                        return None;
                    };
                    if member.status != group::MemberStatus::Pending
                        || member.invite_id.as_deref() != Some(invite_id.as_str())
                        || member.signing_public_key.as_slice()
                            != decision.signing_public_key.as_slice()
                    {
                        return None;
                    }
                    member.invite_id = None;
                    if decision.accepted {
                        member.status = group::MemberStatus::Active;
                        member.last_seen = Some(decision.decided_at);
                        Some((true, false))
                    } else {
                        member.status = group::MemberStatus::Revoked;
                        member.revoked_at = Some(decision.decided_at);
                        Some((true, local_is_owner))
                    }
                });

                let Some((changed, should_remove_from_mls)) = transition else {
                    return Ok(ControllerResult::unchanged());
                };
                if decision.accepted {
                    let identity = self.profile.read().identity.clone();
                    let _ = discovery::publish_group_presence(&identity, group_id, now);
                }
                if should_remove_from_mls {
                    let removal = self.profile_store.edit(|profile| {
                        let bundle = mls::prepare_remove_member(
                            &mut profile.identity,
                            group_id,
                            &device_id,
                        )?;
                        let state = mls::apply_pending_commit(&mut profile.identity, group_id)?;
                        if let Some(group) = profile
                            .groups
                            .entries
                            .values_mut()
                            .find(|group| group.id == group_id)
                        {
                            group.key_epoch = state.epoch;
                        }
                        anyhow::Ok(bundle)
                    });
                    match removal {
                        Ok(bundle) => publish(EnvelopeBuilder::mls(
                            group_id,
                            MlsMessageKind::MlsCommit,
                            bundle.epoch,
                            bundle.commit,
                        )),
                        Err(error) => log::warn!(
                            "Unable to remove declined invite from MLS group={}: {error}",
                            display_group_id(group_id)
                        ),
                    }
                }
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: changed,
                })
            }

            discovery_packet::Body::Presence(presence) => {
                let now = now_ts().seconds.max(0) as u64;
                let Some(group_ids) = discovery::decode_presence_group_ids(&presence) else {
                    log::warn!("Dropping group presence with invalid group IDs");
                    return Ok(ControllerResult::unchanged());
                };
                let Ok(member_id): Result<[u8; 8], _> = presence.member_id.as_slice().try_into()
                else {
                    log::warn!("Dropping group presence with invalid member ID");
                    return Ok(ControllerResult::unchanged());
                };
                if presence.expires_at < now {
                    log::trace!("Ignoring expired group presence");
                    return Ok(ControllerResult::unchanged());
                }
                if presence.observed_at > now.saturating_add(30) {
                    log::warn!("Dropping group presence from a clock over 30 seconds ahead");
                    return Ok(ControllerResult::unchanged());
                }
                if presence.expires_at
                    > presence
                        .observed_at
                        .saturating_add(DEFAULT_PRESENCE_TTL_SECS)
                {
                    log::warn!("Dropping group presence with an invalid lifetime");
                    return Ok(ControllerResult::unchanged());
                }
                let members = {
                    let profile = self.profile.read();
                    let mut members = Vec::new();
                    for group_id in group_ids {
                        let Some(group) = profile
                            .groups
                            .entries
                            .values()
                            .find(|group| group.id == group_id)
                        else {
                            log::debug!(
                                "Ignoring group presence for unknown group group={} member={}",
                                display_group_id(group_id),
                                short_binary_id(&member_id)
                            );
                            continue;
                        };
                        let matches = group
                            .members
                            .values()
                            .filter(|member| {
                                member.status == MemberStatus::Active
                                    && discovery::member_fingerprint(&member.signing_public_key)
                                        == member_id
                            })
                            .collect::<Vec<_>>();
                        match matches.as_slice() {
                            [member] => members.push((group_id, (*member).clone())),
                            [] => log::debug!(
                                "Ignoring group presence for unknown member group=\"{}\" ({}) member={}",
                                group.name,
                                display_group_id(group_id),
                                short_binary_id(&member_id)
                            ),
                            _ => log::warn!(
                                "Ignoring group presence with ambiguous member ID group=\"{}\" ({}) member={}",
                                group.name,
                                display_group_id(group_id),
                                short_binary_id(&member_id)
                            ),
                        }
                    }
                    members
                };
                let Some((_, signer)) = members.first() else {
                    return Ok(ControllerResult::unchanged());
                };
                if members
                    .iter()
                    .any(|(_, member)| member.signing_public_key != signer.signing_public_key)
                    || !discovery::verify_group_presence(&presence, &signer.signing_public_key)
                {
                    log::warn!("Dropping group presence with invalid signature");
                    return Ok(ControllerResult::unchanged());
                }
                let ui_changed = members
                    .into_iter()
                    .fold(false, |changed, (group_id, member)| {
                        let member_changed = self
                            .observe_group_member_activity(
                                group_id,
                                &member.device_id,
                                member.signing_public_key,
                                presence.observed_at,
                            )
                            .unwrap_or(false);
                        changed || member_changed
                    });
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed,
                })
            }

            discovery_packet::Body::Invite(invite) => {
                let now = now_ts().seconds.max(0) as u64;
                let group_bytes: [u8; 16] = match invite.group_id.as_slice().try_into() {
                    Ok(group_id) => group_id,

                    Err(_) => {
                        log::warn!("Dropping discovery invite with invalid group ID");

                        return Ok(ControllerResult::unchanged());
                    }
                };

                let group_id = u128::from_be_bytes(group_bytes);
                if self.profile.read().groups.is_in_group(group_id) {
                    log::debug!(
                        "Ignoring discovery invite for a group this device already joined group={}",
                        display_group_id(group_id)
                    );
                    return Ok(ControllerResult::unchanged());
                }
                let Some(invite_id) = discovery::uuid_string(&invite.invite_id) else {
                    log::warn!("Dropping discovery invite with invalid invite ID");
                    return Ok(ControllerResult::unchanged());
                };
                let Ok(target_signing_public_key): Result<[u8; 32], _> =
                    invite.target_signing_public_key.as_slice().try_into()
                else {
                    log::warn!("Dropping discovery invite with invalid target identity");
                    return Ok(ControllerResult::unchanged());
                };
                if target_signing_public_key != self.profile.read().identity.signing_public_key() {
                    return Ok(ControllerResult::unchanged());
                }
                if !discovery::invite_timestamp_valid(invite.expires_at, now) {
                    log::warn!(
                        "Dropping discovery invite outside validity window expires_at={} now={} delta={}s",
                        invite.expires_at,
                        now,
                        i128::from(invite.expires_at) - i128::from(now)
                    );
                    return Ok(ControllerResult::unchanged());
                }
                let sender_signing_public_key: [u8; 32] =
                    match invite.sender_signing_public_key.as_slice().try_into() {
                        Ok(key) => key,
                        Err(_) => {
                            log::warn!("Dropping discovery invite with invalid sender signing key");
                            return Ok(ControllerResult::unchanged());
                        }
                    };
                let sender_device_id = uid_for_public_key(&sender_signing_public_key);
                let mut members = std::collections::BTreeMap::<String, group::GroupMember>::new();

                for member in invite.members {
                    let signing_public_key: [u8; 32] = match member.signing_public_key.try_into() {
                        Ok(key) => key,

                        Err(_) => {
                            log::warn!(
                                "Dropping discovery invite with invalid \
                                         member signing key"
                            );

                            return Ok(ControllerResult::unchanged());
                        }
                    };

                    let encryption_public_key: [u8; 32] =
                        match member.encryption_public_key.try_into() {
                            Ok(key) => key,

                            Err(_) => {
                                log::warn!(
                                    "Dropping discovery invite with invalid \
                                         member encryption key"
                                );

                                return Ok(ControllerResult::unchanged());
                            }
                        };

                    let role = match GroupMemberRole::try_from(member.role).ok() {
                        Some(GroupMemberRole::GroupOwner) => group::MemberRole::Owner,
                        Some(GroupMemberRole::GroupAdmin) => group::MemberRole::Admin,
                        Some(GroupMemberRole::GroupMember) => group::MemberRole::Member,
                        Some(GroupMemberRole::GroupObserver) => group::MemberRole::Observer,
                        _ => {
                            log::warn!("Dropping discovery invite with invalid member role");
                            return Ok(ControllerResult::unchanged());
                        }
                    };

                    let device_id = uid_for_public_key(&signing_public_key);
                    let status = match GroupMemberStatus::try_from(member.status).ok() {
                        Some(GroupMemberStatus::GroupPending) => group::MemberStatus::Pending,
                        Some(GroupMemberStatus::GroupActive) => group::MemberStatus::Active,
                        Some(GroupMemberStatus::GroupRevoked) => group::MemberStatus::Revoked,
                        _ => {
                            log::warn!("Dropping discovery invite with invalid member status");
                            return Ok(ControllerResult::unchanged());
                        }
                    };

                    members.insert(
                        device_id.clone(),
                        group::GroupMember {
                            device_id,
                            display_name: member.display_name,
                            signing_public_key,
                            encryption_public_key,
                            role,
                            status,
                            joined_at: member.joined_at,
                            invite_id: (status == group::MemberStatus::Pending)
                                .then_some(invite_id.clone()),
                            revoked_at: None,
                            last_seen: None,
                        },
                    );
                }

                let owners = members
                    .values()
                    .filter(|member| {
                        member.role == group::MemberRole::Owner
                            && member.status == group::MemberStatus::Active
                    })
                    .map(|member| member.device_id.clone())
                    .collect::<Vec<_>>();
                let [owner_device_id] = owners.as_slice() else {
                    log::warn!("Dropping discovery invite without exactly one active owner");
                    return Ok(ControllerResult::unchanged());
                };
                let request = discovery::NearbyInviteRequest {
                    request_id: invite_id.clone(),
                    invite_id,
                    discovery_id: String::new(),
                    group_id,
                    welcome: invite.welcome,
                    group_name: invite.group_name,
                    owner_device_id: owner_device_id.clone(),
                    members,
                    sender_device_id,
                    sender_signing_public_key,
                    target_signing_public_key,
                    expires_at: invite.expires_at,
                    protocol: match GroupProtocol::try_from(invite.protocol)
                        .unwrap_or(GroupProtocol::Mls)
                    {
                        GroupProtocol::StaticGroupKey => group::GroupProtocol::StaticGroupKey,
                        GroupProtocol::TransportOnly => group::GroupProtocol::TransportOnly,
                        _ => group::GroupProtocol::Mls,
                    },
                    static_key_packages: invite
                        .static_key_packages
                        .into_iter()
                        .map(Into::into)
                        .collect(),
                    signature: invite.signature,
                };

                if !request.verify() {
                    log::warn!(
                        "Dropping discovery invite group={} \
                             because signature verification failed",
                        display_group_id(group_id)
                    );

                    return Ok(ControllerResult::unchanged());
                }

                self.profile_store.edit(|profile| {
                    let Some(existing) = profile
                        .groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                    else {
                        return false;
                    };
                    let sender_authorized = existing
                        .members
                        .get(&request.sender_device_id)
                        .is_some_and(|member| {
                            member.status == group::MemberStatus::Active
                                && member.role.can_manage_members()
                                && member.signing_public_key == request.sender_signing_public_key
                        });
                    if !sender_authorized {
                        return false;
                    }
                    for member in request.members.values().filter(|member| {
                        member.invite_id.as_deref() == Some(request.invite_id.as_str())
                    }) {
                        existing.add_or_update_member(member.clone());
                    }
                    true
                });

                log::trace!(
                    "Staging discovery MLS invite group=\"{}\" id={} \
                         sender={}",
                    request.group_name,
                    display_group_id(group_id),
                    request.sender_device_id
                );
                let invite_id = request.invite_id.clone();
                discovery::stage_inbound_invite(request);
                if let Some((resolved_group_id, accepted)) =
                    discovery::resolved_invite_decision(&invite_id, now_ts().seconds.max(0) as u64)
                {
                    let identity = self.profile.read().identity.clone();
                    discovery::publish_invite_decision(
                        &identity,
                        &invite_id,
                        resolved_group_id,
                        accepted,
                        now_ts().seconds.max(0) as u64,
                    );
                }
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            discovery_packet::Body::Announcement(announcement) => {
                let Some(device) = discovery::device_from_announcement(announcement) else {
                    return Ok(ControllerResult::unchanged());
                };
                let changed = self.profile.read().groups.entries.values().any(|group| {
                    group.members.get(&device.device_id).is_some_and(|member| {
                        member.signing_public_key == device.signing_public_key
                            && member.display_name != device.display_name
                    })
                });
                if changed {
                    self.profile_store.edit(|profile| {
                        for group in profile.groups.entries.values_mut() {
                            let Some(member) = group.members.get_mut(&device.device_id) else {
                                continue;
                            };
                            if member.signing_public_key == device.signing_public_key
                                && member.display_name != device.display_name
                            {
                                member.display_name.clone_from(&device.display_name);
                            }
                        }
                    });
                }
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
        }
    }
}

fn command_publish_policy(content: &ApplicationContent, group_id: GroupId) -> PublishPolicy {
    let Some(cmd) = content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    else {
        return PublishPolicy::default();
    };
    let group = group::encode_group_id(group_id);
    match cmd {
        Cmd::UpdatePli(update) => PublishPolicy {
            coalesce_key: Some((group, b"pli".to_vec())),
            expires_at: update
                .location
                .as_ref()
                .map_or(content.sent_at, |location| location.ts)
                .saturating_add(180),
        },
        Cmd::MoveFeature(moved) => PublishPolicy {
            coalesce_key: Some((group, format!("move:{}", moved.uid).into_bytes())),
            expires_at: content.sent_at.saturating_add(10 * 60),
        },
        Cmd::PublishWebrtcSignal(signal) => PublishPolicy {
            coalesce_key: signal.signal.as_ref().map(|signal| {
                (
                    group,
                    format!("webrtc:{}:{}", signal.from_uid, signal.to_uid).into_bytes(),
                )
            }),
            expires_at: content.sent_at.saturating_add(60),
        },
        Cmd::UpdateStream(stream) => PublishPolicy {
            coalesce_key: stream
                .stream
                .as_ref()
                .map(|stream| (group, format!("stream:{}", stream.stream_uid).into_bytes())),
            expires_at: 0,
        },
        _ => PublishPolicy::default(),
    }
}

fn command_log_summary(content: &ApplicationContent) -> String {
    match content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    {
        Some(Cmd::AddFeature(add)) => add.feature.as_ref().map_or_else(
            || "action=add kind=feature object=missing".to_owned(),
            |feature| {
                format!(
                    "action=add kind={} object={}",
                    feature_kind(&builder::expand_feature(feature.clone())),
                    short_id(&feature.uid)
                )
            },
        ),
        Some(Cmd::UpdateFeature(update)) => update.feature.as_ref().map_or_else(
            || "action=update kind=feature object=missing".to_owned(),
            |feature| {
                format!(
                    "action=update kind={} object={}",
                    feature_kind(&builder::expand_feature(feature.clone())),
                    short_id(&feature.uid)
                )
            },
        ),
        Some(Cmd::RemoveFeatures(remove)) => {
            format!("action=remove objects={}", remove.uids.len())
        }
        Some(Cmd::UpdatePli(update)) => update.location.as_ref().map_or_else(
            || "action=update kind=pli location=missing".to_owned(),
            |_| "action=update kind=pli".to_owned(),
        ),
        Some(Cmd::SendChatMessage(_)) => "action=send kind=chat".to_owned(),
        Some(Cmd::SendPicture(_)) => "action=send kind=picture".to_owned(),
        Some(Cmd::UpdateStream(_)) => "action=update kind=camera-stream".to_owned(),
        Some(Cmd::PublishWebrtcSignal(_)) => "action=send kind=webrtc-signal".to_owned(),
        Some(Cmd::SetGroupMemberRole(_)) => "action=update kind=group-role".to_owned(),
        Some(Cmd::MoveFeature(moved)) => {
            format!("action=move kind=feature object={}", short_id(&moved.uid))
        }
        None => "action=send kind=unknown".to_owned(),
    }
}

fn command_object_id(content: &ApplicationContent, own_uid: &str) -> Option<String> {
    match content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    {
        Some(Cmd::AddFeature(add)) => add.feature.as_ref().map(|feature| feature.uid.clone()),
        Some(Cmd::UpdateFeature(update)) => {
            update.feature.as_ref().map(|feature| feature.uid.clone())
        }
        Some(Cmd::MoveFeature(moved)) => Some(moved.uid.clone()),
        Some(Cmd::UpdatePli(_)) => Some(own_uid.to_owned()),
        _ => None,
    }
}

fn prepare_local_restore(
    objects: Vec<MapObjectInfo>,
    store: &LocalMapStore,
    own_uid: &str,
) -> VecDeque<MapObjectInfo> {
    const RESTORE_PAGE_SIZE: usize = 100;
    let now = now_ts().seconds.max(0) as u64;
    let mut plis = Vec::new();
    let mut features = Vec::new();

    for info in objects {
        match &info.payload {
            MapObjectPayload::Pli(pli)
                if pli.uid != own_uid && PliFreshness::at(pli.ts, now) != PliFreshness::Expired =>
            {
                plis.push(info);
            }
            MapObjectPayload::Feature(_) => features.push(info),
            MapObjectPayload::Pli(_) | MapObjectPayload::SelfMarker(_) => {
                store.remove(&info.object_id);
            }
        }
    }

    let mut ordered = VecDeque::with_capacity(plis.len() + features.len());
    let mut pli = plis.into_iter();
    let mut feature = features.into_iter();

    loop {
        let before = ordered.len();
        ordered.extend(pli.by_ref().take(RESTORE_PAGE_SIZE));
        ordered.extend(feature.by_ref().take(RESTORE_PAGE_SIZE));
        if ordered.len() == before {
            break;
        }
    }
    ordered
}
