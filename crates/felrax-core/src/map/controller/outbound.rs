//! Outbound message processing for map controller.

mod chat;
mod tak;

use super::{
    ApplicationContent, BTreeSet, ControllerResult, EnvelopeBuilder, Feature, GpsLocation,
    GpsOrigin, GpsReceiver, GroupId, Identity, Map, MapController, MapError, MapStateHandle,
    OutboundGroupMessage, OutboundObjectUpdate, PLI_GROUP_SPACING, PliFreshness, PublishObserver,
    PublishUpdateKind, RenderEvent, StreamAnnounce, StreamTransport, command_log_summary,
    command_object_id, command_publish_policy, display_group_id, now_ts,
};
use crate::camera::{STREAM_ANNOUNCE_INTERVAL, VideoCodec};
use crate::map::renderer::RenderReceiver as _;

#[cfg(not(target_arch = "wasm32"))]
use crate::camera::rtp::multicast_group_for;

impl MapController {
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
