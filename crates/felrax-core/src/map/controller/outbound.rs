use super::*;

impl MapController {
    fn route_history_batch_interval(&self) -> web_time::Duration {
        let seconds = self
            .profile
            .read()
            .settings
            .location_interval_seconds()
            .max(ROUTE_HISTORY_MIN_INTERVAL_SECONDS as u32)
            as u64;
        web_time::Duration::from_secs(seconds)
    }

    pub(crate) fn route_history_upload_due(&self) -> bool {
        if self.profile_store.is_hosted_view() {
            return false;
        }
        let now = web_time::Instant::now();
        let interval = self.route_history_batch_interval();
        let interval_elapsed = self
            .last_route_history_batch_at
            .is_none_or(|last| now.duration_since(last) >= interval);
        interval_elapsed
            && (self.route_history_upload_dirty
                || self
                    .last_route_history_probe_at
                    .is_none_or(|last| now.duration_since(last) >= interval))
    }

    pub(crate) fn send_tak(&self, cot: Option<String>) {
        let Some(cot) = cot else {
            return;
        };
        if let Some(forwarder) = self.tak_forwarder.as_ref() {
            let _ = forwarder.send(cot);
        }
    }

    pub(crate) fn send_tak_feature(&self, feature: &Feature) {
        self.send_tak(crate::tak::encode_feature(
            feature,
            now_ts().seconds.max(0) as u64,
        ));
    }

    pub(super) fn send_tak_pli_if_due(&mut self, gps: &GpsLocation) {
        let Some(forwarder) = self.tak_forwarder.as_ref() else {
            return;
        };
        let (enabled, interval) = {
            let profile = self.profile.read();
            (
                gps.origin == GpsOrigin::Manual || profile.settings.location_enabled,
                profile.settings.location_interval_seconds().max(1) as u64,
            )
        };
        if !enabled {
            return;
        }
        let now = now_ts().seconds.max(0) as u64;
        if self
            .last_tak_pli_broadcast_at
            .is_some_and(|last| now.saturating_sub(last) < interval)
        {
            return;
        }
        let profile = self.profile.read();
        let pli = Pli {
            uid: profile.identity.uid.clone(),
            callsign: profile.identity.callsign.clone(),
            pos: Some(crate::felrax_message::Point {
                lat: gps.latitude,
                lon: gps.longitude,
            }),
            ts: gps.timestamp,
            accuracy_m: (gps.accuracy.is_finite() && gps.accuracy > 0.0).then_some(gps.accuracy),
            speed_mps: gps.speed,
            provider: gps.provider.label().to_owned(),
            elapsed_realtime_ns: gps.elapsed_realtime_ns.unwrap_or_default(),
        };
        let Some(cot) = crate::tak::encode_pli(&pli) else {
            return;
        };
        if forwarder.send(cot).is_ok() {
            self.last_tak_pli_broadcast_at = Some(now);
        }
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
        self.send_tak_feature(&feature);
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
        self.send_tak_feature(&feature);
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
            self.pending_pli
                .retain(|_, pending| !Self::same_pli_fix(pending, &location));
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
            if self
                .last_pli_location
                .as_ref()
                .is_some_and(|last| Self::same_pli_fix(last, gps))
                || self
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

    pub(crate) fn queue_route_history_sample(&mut self, gps: &GpsLocation) {
        if self.profile_store.is_hosted_view() {
            return;
        }
        let _ = gps;
        self.route_history_upload_dirty = true;
    }

    pub(crate) fn flush_pending_route_history(&mut self) -> usize {
        if self.profile_store.is_hosted_view() {
            return 0;
        }
        let now = web_time::Instant::now();
        let interval = self.route_history_batch_interval();
        if !self.route_history_upload_due() {
            return 0;
        }
        if !self.route_history_upload_dirty
            && self
                .last_route_history_probe_at
                .is_some_and(|last| now.duration_since(last) < interval)
        {
            return 0;
        }
        let groups = self
            .profile
            .read()
            .groups
            .active_location_groups()
            .into_iter()
            .map(|group| group.id)
            .collect::<Vec<_>>();
        if groups.is_empty() {
            self.route_history_upload_dirty = false;
            self.last_route_history_probe_at = Some(now);
            return 0;
        }
        let mut samples_by_group = BTreeMap::new();
        {
            let state = self.map_state.read();
            let routes = state.routes.read();
            for group in &groups {
                let watermark = routes.upload_watermark(*group);
                let mut samples = routes
                    .tracks()
                    .flat_map(|track| {
                        track
                            .raw_points()
                            .iter()
                            .filter(|point| {
                                point.source == crate::map::RoutePointSource::Local
                                    && point.timestamp > watermark
                            })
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
                samples.sort_by_key(|sample| sample.ts);
                samples.truncate(ROUTE_HISTORY_BATCH_SIZE);
                if !samples.is_empty() {
                    samples_by_group.insert(*group, samples);
                }
            }
        }
        if samples_by_group.is_empty() {
            self.route_history_upload_dirty = false;
            self.last_route_history_probe_at = Some(now);
            return 0;
        }
        let destination_groups = samples_by_group.keys().copied().collect::<Vec<_>>();
        let samples_for_send = samples_by_group.clone();
        let (_, queued) = self.broadcast_to_tracked_status_kind(
            &destination_groups,
            None,
            false,
            move |identity, group, sequence| {
                let mut samples = samples_for_send.get(&group).cloned().unwrap_or_default();
                for sample in &mut samples {
                    if sample.callsign.is_empty() {
                        sample.callsign.clone_from(&identity.callsign);
                    }
                }
                EnvelopeBuilder::track_history_batch_command(identity, group, sequence, samples)
            },
        );
        if !queued {
            return 0;
        }
        let mut sent = 0;
        {
            let state = self.map_state.read();
            let mut routes = state.routes.write();
            for (group, samples) in &samples_by_group {
                if let Some(last) = samples.last() {
                    routes.set_upload_watermark(*group, last.ts);
                    sent += samples.len();
                }
            }
        }
        self.map_state.read().route_history.queue();
        self.route_history_upload_dirty = true;
        self.last_route_history_batch_at = Some(now);
        log::debug!(
            "Queued route history batch samples={} groups={} interval={}s",
            sent,
            samples_by_group.len(),
            interval.as_secs()
        );
        sent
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
        let identity = self.profile.read().identity.clone();
        self.send_tak(Some(crate::tak::encode_chat(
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
