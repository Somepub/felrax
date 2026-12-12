//! Outbound message processing for map controller.

use super::{
    ApplicationContent, BTreeSet, ChatMessage, ControllerResult, EnvelopeBuilder, Feature,
    GpsLocation, GpsOrigin, GpsReceiver, GroupId, Identity, Map, MapController, MapError,
    MapStateHandle, OutboundGroupMessage, OutboundObjectUpdate, PLI_GROUP_SPACING, Pli,
    PliFreshness, PublishObserver, PublishUpdateKind, RenderEvent, StreamAnnounce, StreamTransport,
    command_log_summary, command_object_id, command_publish_policy, display_group_id, now_ts,
};
use crate::map::renderer::RenderReceiver as _;
use crate::{
    camera::{STREAM_ANNOUNCE_INTERVAL, VideoCodec},
    felrax_message,
    map::{PliSymbolAppearance, TakDeliveryDestination},
    tak::{self, TAK_BROADCAST_GROUP},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::camera::rtp::multicast_group_for;

impl MapController {
    pub(crate) fn send_tak(&self, cot: Option<String>) {
        let Some(cot) = cot else {
            return;
        };
        if let Some(forwarder) = self.tak_forwarder.as_ref() {
            let _ = forwarder.send(tak::TakOutboundMessage {
                cot,
                server_ids: None,
                group_name: None,
                all_active_groups: false,
            });
        }
    }

    pub(crate) fn send_tak_to_servers(&self, cot: Option<String>, server_ids: &[String]) -> bool {
        let (Some(cot), Some(forwarder)) = (cot, self.tak_forwarder.as_ref()) else {
            return false;
        };
        let mut server_ids = server_ids.to_vec();
        server_ids.sort_unstable();
        server_ids.dedup();
        !server_ids.is_empty()
            && forwarder
                .send(tak::TakOutboundMessage {
                    cot,
                    server_ids: Some(server_ids),
                    group_name: None,
                    all_active_groups: false,
                })
                .is_ok()
    }

    pub(crate) fn send_tak_to_server_group(
        &self,
        cot: String,
        server_id: &str,
        group: &str,
    ) -> bool {
        let Some(forwarder) = self.tak_forwarder.as_ref() else {
            return false;
        };
        forwarder
            .send(tak::TakOutboundMessage {
                cot,
                server_ids: Some(vec![server_id.to_owned()]),
                group_name: Some(group.to_owned()),
                all_active_groups: false,
            })
            .is_ok()
    }

    fn send_tak_to_active_groups(
        &self,
        cot: String,
        server_ids: &[String],
        group_name: Option<&str>,
    ) -> bool {
        let Some(forwarder) = self.tak_forwarder.as_ref() else {
            return false;
        };
        let mut server_ids = server_ids.to_vec();
        server_ids.sort_unstable();
        server_ids.dedup();
        !server_ids.is_empty()
            && forwarder
                .send(tak::TakOutboundMessage {
                    cot,
                    server_ids: Some(server_ids),
                    group_name: group_name.map(str::to_owned),
                    all_active_groups: true,
                })
                .is_ok()
    }

    pub(crate) fn send_tak_feature_to_servers(
        &self,
        feature: &Feature,
        server_ids: &[String],
    ) -> bool {
        let identity = self.profile.read().identity.clone();
        self.send_tak_to_servers(
            tak::encode_feature_with_sender(
                feature,
                now_ts().seconds.max(0) as u64,
                &identity.uid,
                &identity.callsign,
            ),
            server_ids,
        )
    }

    pub(crate) fn send_tak_feature_to_destinations(
        &self,
        feature: &Feature,
        destinations: &[TakDeliveryDestination],
    ) -> bool {
        let identity = self.profile.read().identity.clone();
        let Some(cot) = tak::encode_feature_with_sender(
            feature,
            now_ts().seconds.max(0) as u64,
            &identity.uid,
            &identity.callsign,
        ) else {
            return false;
        };
        let mut sent = false;
        for destination in destinations {
            if let Some(group_name) = destination.group_name.as_deref() {
                sent |=
                    self.send_tak_to_server_group(cot.clone(), &destination.server_id, group_name);
            } else {
                sent |= self.send_tak_to_server_group(
                    cot.clone(),
                    &destination.server_id,
                    TAK_BROADCAST_GROUP,
                );
            }
        }
        sent
    }

    pub(super) fn send_tak_pli_if_due(&mut self, gps: &GpsLocation) {
        let (enabled, interval, configured_servers) = {
            let profile = self.profile.read();
            (
                profile.settings.location_enabled,
                profile.settings.location_interval_seconds().max(1) as u64,
                profile
                    .settings
                    .tak_servers
                    .iter()
                    .filter(|server| {
                        server.enabled && server.send_to_tak && server.send_location_to_tak
                    })
                    .map(|server| server.id.clone())
                    .collect::<Vec<_>>(),
            )
        };
        if !enabled {
            return;
        }
        let now = now_ts().seconds.max(0) as u64;
        let server_ids = configured_servers
            .into_iter()
            .filter(|server_id| self.connected_tak_servers.contains(server_id))
            .filter(|server_id| {
                self.last_tak_pli_broadcast_at
                    .get(server_id)
                    .is_none_or(|last| now.saturating_sub(*last) >= interval)
            })
            .collect::<Vec<_>>();
        if server_ids.is_empty() {
            return;
        }
        let mut report_location = gps.clone();
        if report_location.origin == GpsOrigin::Manual {
            report_location.timestamp = now;
        } else if now.saturating_sub(report_location.timestamp) > 40 {
            return;
        }
        let Some(cot) = self.encode_tak_pli(&report_location) else {
            return;
        };
        if self.send_tak_to_active_groups(cot, &server_ids, None) {
            for server_id in server_ids {
                self.last_tak_pli_broadcast_at.insert(server_id, now);
            }
        }
    }

    fn encode_tak_pli(&self, gps: &GpsLocation) -> Option<String> {
        let profile = self.profile.read();
        let stale_after_secs = u64::from(profile.settings.location_interval_seconds())
            .max(profile.settings.location_max_silence_seconds())
            .saturating_add(10)
            .max(40);
        let pli = Pli {
            uid: profile.identity.uid.clone(),
            callsign: profile.identity.callsign.clone(),
            pos: Some(felrax_message::Point {
                lat: gps.latitude,
                lon: gps.longitude,
            }),
            ts: gps.timestamp,
            accuracy_m: (gps.accuracy.is_finite() && gps.accuracy > 0.0).then_some(gps.accuracy),
            speed_mps: gps.speed,
            provider: gps.provider.label().to_owned(),
            elapsed_realtime_ns: gps.elapsed_realtime_ns.unwrap_or_default(),
            course_degrees: gps.heading_deg,
            symbol_style: felrax_message::PliSymbolKind::from(profile.settings.pli_symbol.style)
                as i32,
            symbol_sidc: Some(profile.settings.pli_symbol.milsymbol_builder.to_sidc()),
            symbol_icon: Some(
                PliSymbolAppearance::from(&profile.settings.pli_symbol).phosphor_icon,
            ),
        };
        tak::encode_pli_with_stale(&pli, stale_after_secs)
    }

    pub(crate) fn on_tak_server_connected(&mut self, server_id: &str) -> ControllerResult {
        let now = now_ts().seconds.max(0) as u64;
        if self
            .last_tak_pli_broadcast_at
            .get(server_id)
            .is_some_and(|last| now.saturating_sub(*last) > 40)
        {
            self.last_tak_pli_broadcast_at.remove(server_id);
        }
        self.connected_tak_servers.insert(server_id.to_owned());
        let current_location = {
            let state = self.map_state.read();
            (!state.is_current_gps_cached())
                .then(|| state.current_gps.read().clone())
                .flatten()
        };
        if let Some(location) = current_location.as_ref() {
            self.send_tak_pli_if_due(location);
        }
        ControllerResult::unchanged()
    }

    pub(crate) fn on_tak_server_disconnected(&mut self, server_id: &str) {
        self.connected_tak_servers.remove(server_id);
    }

    pub fn tick_pli(&mut self, map: &mut Map) -> Result<ControllerResult, MapError> {
        self.refresh_camera_stream_announcement();
        let expired = {
            let state = self.map_state.read();
            let now = now_ts().seconds.max(0) as u64;
            state
                .pli
                .read()
                .entries()
                .values()
                .filter(|pli| PliFreshness::at(pli.ts, now) == PliFreshness::Expired)
                .map(|pli| pli.uid.clone())
                .collect::<Vec<_>>()
        };
        let current_location = {
            let state = self.map_state.read();
            (!state.is_current_gps_cached())
                .then(|| state.current_gps.read().clone())
                .flatten()
        };
        if let Some(location) = current_location.as_ref() {
            self.send_tak_pli_if_due(location);
        }
        let render = self
            .renderer
            .write()
            .render(map, &self.map_state, RenderEvent::TickPli)?;
        for uid in expired {
            self.local_map_store.remove(&uid);
        }
        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: render.map_changed,
        })
    }

    fn refresh_camera_stream_announcement(&mut self) {
        let Some((uid, transport, codec)) = self.active_camera_stream.clone() else {
            return;
        };
        if self
            .last_camera_stream_announce_at
            .is_some_and(|last| last.elapsed() < STREAM_ANNOUNCE_INTERVAL)
        {
            return;
        }
        self.broadcast_stream_announce_to(
            &uid,
            transport,
            codec,
            true,
            true,
            &self.camera_stream_groups,
        );
        self.last_camera_stream_announce_at = Some(web_time::Instant::now());
    }

    pub fn tick_location(&mut self, map: &mut Map) -> Result<ControllerResult, MapError> {
        if self.map_state.read().is_current_gps_cached() {
            return Ok(ControllerResult::unchanged());
        }
        let location = self.map_state.read().current_gps.read().clone();
        if let Some(mut location) = location
            && self
                .last_pli_location
                .as_ref()
                .is_none_or(|last| !Self::same_pli_fix(last, &location))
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

    pub(super) fn publish_feature_added_to(
        &self,
        feature: Feature,
        groups: &[GroupId],
        publication: &PublishObserver,
    ) -> usize {
        self.broadcast_to_tracked(groups, Some(publication), |identity, group, sequence| {
            EnvelopeBuilder::add_feature_command(identity, group, sequence, feature.clone())
        })
    }

    pub(super) fn defer_feature_removed_to(&mut self, uid: String, groups: &[GroupId]) {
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
            for uid in uids {
                let sent = self.broadcast_to(&[group], |identity, group, sequence| {
                    EnvelopeBuilder::remove_features_command(
                        identity,
                        group,
                        sequence,
                        vec![uid.clone()],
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

    /// Keep the newest pending fix for each group with location sharing enabled. A destination
    /// still needs its own protocol envelope/key. Suppressing an identical pending/in-flight fix
    /// here does not merge ciphertext across groups.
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
            if self
                .pli_in_flight
                .get(&group)
                .is_some_and(|in_flight| Self::same_pli_fix(in_flight, gps))
                || self
                    .pending_pli
                    .get(&group)
                    .is_some_and(|pending| Self::same_pli_fix(pending, gps))
            {
                continue;
            }
            self.pending_pli.insert(group, gps.clone());
        }
        if count > 0 && self.next_pli_group_send_at.is_none() {
            self.next_pli_group_send_at = Some(web_time::Instant::now());
        }
    }

    pub(crate) fn queue_pli_appearance(&mut self, gps: &GpsLocation) {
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
        for group in &groups {
            self.pending_pli.insert(*group, gps.clone());
        }
        if !groups.is_empty() && self.next_pli_group_send_at.is_none() {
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
        let symbol = self.profile.read().settings.pli_symbol.clone();
        if self.pli_in_flight.contains_key(&group) {
            self.next_pli_group_send_at = Some(web_time::Instant::now() + PLI_GROUP_SPACING);
            return 0;
        }
        let (_, queued) = self.broadcast_to_tracked_status_kind(
            &[group],
            None,
            true,
            |identity, group, sequence| {
                EnvelopeBuilder::pli_command(identity, group, sequence, gps, &symbol)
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
        codec: VideoCodec,
        is_active: bool,
        lease_renewal: bool,
        groups: &[GroupId],
    ) {
        self.broadcast_to(groups, |identity, group, sequence| {
            let stream = StreamAnnounce {
                stream_uid: uid.to_string(),
                active: is_active,
                transport: transport as i32,
                stream_url: String::new(),
                multicast_group: if transport == StreamTransport::RtpUdp {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        multicast_group_for(uid)
                    }
                    #[cfg(target_arch = "wasm32")]
                    {
                        String::new()
                    }
                } else {
                    String::new()
                },
                rtp_port: if transport == StreamTransport::RtpUdp {
                    5004
                } else {
                    0
                },
                sender_ip: String::new(),
                video_codec: codec as i32,
                lease_renewal,
            };

            EnvelopeBuilder::stream_announce_command(identity, group, sequence, stream)
        });
    }

    pub fn broadcast_chat_message(&self, to_uid: String, text: String, message_uid: String) {
        if let Some((server_id, room)) = tak::parse_tak_server_group_chat_id(&to_uid) {
            let broadcast_room = tak::is_tak_broadcast_chatroom(room);
            let identity = self.profile.read().identity.clone();
            if broadcast_room
                && !self
                    .profile
                    .read()
                    .settings
                    .tak_servers
                    .iter()
                    .find(|server| server.id == server_id)
                    .is_some_and(|server| server.enabled && server.tak_broadcast_chat_enabled)
            {
                return;
            }
            let room = tak::normalize_tak_chatroom(room);
            let cot = tak::encode_chat_to_room(
                &identity.uid,
                &identity.callsign,
                &room,
                &room,
                &message_uid,
                &text,
            );
            if broadcast_room {
                self.send_tak_to_servers(Some(cot), &[server_id.to_owned()]);
            } else {
                self.send_tak_to_server_group(cot, server_id, &room);
            }
            return;
        }
        if let Some((server_id, recipient_uid)) = tak::parse_tak_server_contact_chat_id(&to_uid) {
            let identity = self.profile.read().identity.clone();
            let cot = tak::encode_chat(
                &identity.uid,
                &identity.callsign,
                recipient_uid,
                &message_uid,
                &text,
            );
            self.send_tak_to_servers(Some(cot), &[server_id.to_owned()]);
            return;
        }
        if let Some(recipient_uid) = to_uid.strip_prefix("tak:") {
            let identity = self.profile.read().identity.clone();
            let cot = tak::encode_chat(
                &identity.uid,
                &identity.callsign,
                recipient_uid,
                &message_uid,
                &text,
            );
            let server_ids = self
                .map_state
                .read()
                .object_info
                .read()
                .get(&to_uid)
                .map(|info| info.tak_server_ids.clone())
                .unwrap_or_default();
            if server_ids.is_empty() {
                self.send_tak(Some(cot));
            } else {
                self.send_tak_to_servers(Some(cot), &server_ids);
            }
            return;
        }
        if let Some(room) = to_uid.strip_prefix("takgroup:") {
            let identity = self.profile.read().identity.clone();
            let room = tak::normalize_tak_chatroom(room);
            let cot = tak::encode_chat_to_room(
                &identity.uid,
                &identity.callsign,
                &room,
                &room,
                &message_uid,
                &text,
            );
            if tak::is_tak_broadcast_chatroom(&room) {
                self.send_tak(Some(cot));
            } else {
                let server_ids = self
                    .profile
                    .read()
                    .settings
                    .tak_servers
                    .iter()
                    .filter(|server| server.enabled && server.send_to_tak)
                    .map(|server| server.id.clone())
                    .collect::<Vec<_>>();
                for server_id in server_ids {
                    self.send_tak_to_server_group(cot.clone(), &server_id, &room);
                }
            }
            return;
        }
        let groups = self.profile.read().groups.active_send_groups();
        let identity = self.profile.read().identity.clone();
        self.send_tak(Some(tak::encode_chat(
            &identity.uid,
            &identity.callsign,
            &to_uid,
            &message_uid,
            &text,
        )));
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

    pub fn broadcast_group_chat_message(
        &self,
        group_id: GroupId,
        text: String,
        message_uid: String,
    ) {
        let enabled = self
            .profile
            .read()
            .groups
            .active_send_groups()
            .contains(&group_id);
        if !enabled {
            return;
        }

        let (identity, group_name, server_ids) = {
            let profile = self.profile.read();
            (
                profile.identity.clone(),
                profile
                    .groups
                    .name_for_id(group_id)
                    .map(str::to_owned)
                    .unwrap_or_else(|| display_group_id(group_id)),
                profile
                    .settings
                    .tak_servers
                    .iter()
                    .filter(|server| server.enabled && server.send_to_tak)
                    .map(|server| server.id.clone())
                    .collect::<Vec<_>>(),
            )
        };
        if !server_ids.is_empty() {
            let cot = tak::encode_chat_to_room(
                &identity.uid,
                &identity.callsign,
                &group_name,
                &group_name,
                &message_uid,
                &text,
            );
            self.send_tak_to_active_groups(cot, &server_ids, Some(&group_name));
        }

        self.broadcast_to(&[group_id], |identity, group, sequence| {
            EnvelopeBuilder::chat_message_command(
                identity,
                group,
                sequence,
                ChatMessage {
                    uid: message_uid.clone(),
                    recipient_uid: String::new(),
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
                let policy = command_publish_policy(&content, group, &identity.uid);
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
                        sequence: 0,
                        policy,
                        publication: publication.cloned(),
                        object_id,
                        is_pli,
                    }
                },
            )
            .collect::<Vec<_>>();
        let queued = messages.len();
        if self.protocol_worker.submit_group_messages(messages) {
            log::trace!("APP TX queued group-protocol batch groups={queued}");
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
}
