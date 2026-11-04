use crate::map;
use crate::{
    diagnostics::{feature_kind, short_binary_id, short_id},
    envelope::{EnvelopeError, builder},
    felrax_message::{
        ApplicationContent, Envelope, Feature, Pli, Point, UpdateFeature, command::Cmd,
        envelope::Body,
    },
    group::GroupId,
    map::{
        MapError, MapObjectInfo, MapObjectPayload,
        controller::{
            CameraEvent, CameraReceiver as _, ChatReceiver as _, ControllerResult,
            FeatureReceiver as _, MapController,
        },
        pli::{PliFreshness, PliLocationUpdate},
        renderer::{RenderEvent, RenderReceiver},
    },
    network::protocol_worker::DecodedGroupApplication,
    notifications::{NotificationEvent, NotificationKind},
    platform,
    profile::ProfileHandle,
    text::normalize_feature_text,
    time::now_ts,
};
use galileo::Map;
use std::collections::BTreeSet;

const MAX_REMOVE_IDS_PER_COMMAND: usize = 3;

pub trait GroupApplicationReceiver {
    fn receive_group_application(
        &mut self,
        map: &mut Map,
        application: DecodedGroupApplication,
    ) -> Result<ControllerResult, MapError>;
}

impl GroupApplicationReceiver for MapController {
    fn receive_group_application(
        &mut self,
        map: &mut Map,
        application: DecodedGroupApplication,
    ) -> Result<ControllerResult, MapError> {
        let DecodedGroupApplication {
            envelope: env,
            group_id,
            group_name,
            content,
            sequence: _,
            sender_device_id: sender_uid,
            sender_public_key: _,
            self_sender,
            member_activity_changed,
            transport_size,
            source,
        } = application;
        let content_clone = content.clone();
        let mut notification = if !self_sender
            && matches!(
                source,
                crate::network::monitor::NetworkIngressSource::Stream
            ) {
            let message_id = short_binary_id(&env.transport_uid);
            match content
                .command
                .as_ref()
                .and_then(|command| command.cmd.as_ref())
            {
                Some(Cmd::AddFeature(_)) => Some(NotificationEvent {
                    id: format!("map-object:{message_id}"),
                    kind: NotificationKind::MapObject,
                    title: "New map object".to_owned(),
                    body: format!("A map object was received in {group_name} from {sender_uid}"),
                }),
                Some(Cmd::UpdateFeature(_)) => Some(NotificationEvent {
                    id: format!("map-object:{message_id}"),
                    kind: NotificationKind::MapObject,
                    title: "Map object updated".to_owned(),
                    body: format!("A map object was updated in {group_name} by {sender_uid}"),
                }),
                Some(Cmd::RemoveFeatures(_)) => Some(NotificationEvent {
                    id: format!("map-object:{message_id}"),
                    kind: NotificationKind::MapObject,
                    title: "Map object removed".to_owned(),
                    body: format!("A map object was removed from {group_name} by {sender_uid}"),
                }),
                Some(Cmd::UpdateStream(_)) => Some(NotificationEvent {
                    id: format!("video-stream:{message_id}"),
                    kind: NotificationKind::VideoStream,
                    title: "Video stream available".to_owned(),
                    body: format!("A video stream is available in {group_name} from {sender_uid}"),
                }),
                _ => None,
            }
        } else {
            None
        };
        let cmd = content.command.ok_or(EnvelopeError::InvalidBody)?;
        let cmd = match cmd.cmd {
            Some(Cmd::MoveFeature(moved)) => {
                let feature = self
                    .map_state
                    .read()
                    .object_info
                    .read()
                    .get(&moved.uid)
                    .and_then(|info| match &info.payload {
                        MapObjectPayload::Feature(feature) => Some(feature.clone()),
                        _ => None,
                    });
                let Some(mut feature) = feature else {
                    log::debug!(
                        "Ignoring move for unknown object={} sender={} group=\"{}\"",
                        short_id(&moved.uid),
                        short_id(&sender_uid),
                        group_name
                    );
                    return Ok(ControllerResult::unchanged());
                };
                feature.pos = Some(Point {
                    lat: moved.latitude_e7 as f64 / 10_000_000.0,
                    lon: moved.longitude_e7 as f64 / 10_000_000.0,
                });
                Some(Cmd::UpdateFeature(UpdateFeature {
                    feature: Some(builder::compact_feature(feature)),
                }))
            }
            other => other,
        };
        let mut result = match cmd {
            Some(Cmd::AddFeature(add)) => {
                let mut feature =
                    builder::expand_feature(add.feature.ok_or(EnvelopeError::MissingFeature)?);
                normalize_feature_text(&mut feature);
                if self.object_is_newer(&feature.uid, content_timestamp(&content_clone)) {
                    return Ok(ControllerResult::unchanged());
                }
                self.discard_pending_local(&feature.uid);

                if self
                    .map_state
                    .read()
                    .hidden_feature_uids
                    .read()
                    .contains(&feature.uid)
                {
                    log::debug!(
                        "Network object ignored source={} action=add kind={} object={} group=\"{}\" reason=locally-hidden",
                        source.wire_name(),
                        feature_kind(&feature),
                        short_id(&feature.uid),
                        group_name
                    );
                    return Ok(ControllerResult::unchanged());
                }

                log::debug!(
                    "Network object accepted source={} action=add kind={} object={} sender={} group=\"{}\" message={} bytes={}",
                    source.wire_name(),
                    feature_kind(&feature),
                    short_id(&feature.uid),
                    short_id(&sender_uid),
                    group_name,
                    short_binary_id(&env.transport_uid),
                    transport_size
                );

                let info = network_feature_info(
                    feature.clone(),
                    &content_clone,
                    group_id,
                    &self.profile,
                    transport_size,
                    &sender_uid,
                );
                let feature_uid = feature.uid.clone();
                let result = self.receive_feature(map, feature, false)?;
                self.map_state.read().object_info.write().upsert(info);
                self.persist_object(&feature_uid);
                Ok(result)
            }

            Some(Cmd::UpdateFeature(update)) => {
                let mut feature =
                    builder::expand_feature(update.feature.ok_or(EnvelopeError::MissingFeature)?);
                normalize_feature_text(&mut feature);
                if self.object_is_newer(&feature.uid, content_timestamp(&content_clone)) {
                    return Ok(ControllerResult::unchanged());
                }
                self.discard_pending_local(&feature.uid);

                if self
                    .map_state
                    .read()
                    .hidden_feature_uids
                    .read()
                    .contains(&feature.uid)
                {
                    log::debug!(
                        "Network object ignored source={} action=update kind={} object={} group=\"{}\" reason=locally-hidden",
                        source.wire_name(),
                        feature_kind(&feature),
                        short_id(&feature.uid),
                        group_name
                    );
                    return Ok(ControllerResult::unchanged());
                }

                log::debug!(
                    "Network object accepted source={} action=update kind={} object={} sender={} group=\"{}\" message={} bytes={}",
                    source.wire_name(),
                    feature_kind(&feature),
                    short_id(&feature.uid),
                    short_id(&sender_uid),
                    group_name,
                    short_binary_id(&env.transport_uid),
                    transport_size
                );

                let info = network_feature_info(
                    feature.clone(),
                    &content_clone,
                    group_id,
                    &self.profile,
                    transport_size,
                    &sender_uid,
                );
                let feature_uid = feature.uid.clone();
                let result = self.receive_feature(map, feature, false)?;
                self.map_state.read().object_info.write().upsert(info);
                self.persist_object(&feature_uid);
                Ok(result)
            }

            Some(Cmd::RemoveFeatures(rem)) => {
                if rem.uids.is_empty() || rem.uids.len() > MAX_REMOVE_IDS_PER_COMMAND {
                    log::warn!(
                        "Dropping invalid remove batch group=\"{}\" objects={}",
                        group_name,
                        rem.uids.len()
                    );
                    return Ok(ControllerResult::unchanged());
                }

                let timestamp = content_timestamp(&content_clone);
                let mut result = ControllerResult::unchanged();
                let mut removed = 0;
                for uid in rem.uids.into_iter().collect::<BTreeSet<_>>() {
                    if self.object_is_newer(&uid, timestamp) {
                        continue;
                    }
                    self.discard_pending_local(&uid);
                    let exists = self.map_state.read().object_info.read().get(&uid).is_some();
                    if !exists {
                        continue;
                    }
                    result.merge(self.remove_feature(map, uid.clone(), false)?);
                    self.map_state.read().object_info.write().remove(&uid);
                    self.remove_persisted_object(&uid);
                    removed += 1;
                }
                log::debug!(
                    "Network objects accepted source={} action=remove objects={} sender={} group=\"{}\" message={} bytes={}",
                    source.wire_name(),
                    removed,
                    short_id(&sender_uid),
                    group_name,
                    short_binary_id(&env.transport_uid),
                    transport_size
                );
                if removed == 0 {
                    notification = None;
                }
                Ok(result)
            }

            Some(Cmd::UpdatePli(update)) => {
                let own_uid = self.profile.read().identity.uid.clone();
                if self_sender || sender_uid == own_uid {
                    log::trace!(
                        "Ignoring self-originated PLI message={}",
                        short_binary_id(&env.transport_uid)
                    );
                    return Ok(ControllerResult::unchanged());
                }

                let update = update.location.ok_or(EnvelopeError::InvalidCommand)?;
                let advertised_callsign = update.callsign.trim().to_owned();
                let callsign = if advertised_callsign.is_empty() {
                    self.profile
                        .read()
                        .groups
                        .entries
                        .values()
                        .find(|group| group.id == group_id)
                        .and_then(|group| group.members.get(&sender_uid))
                        .map(|member| member.display_name.clone())
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| sender_uid.chars().take(10).collect())
                } else {
                    advertised_callsign.clone()
                };
                let location = Pli {
                    uid: sender_uid.clone(),
                    callsign: callsign.clone(),
                    pos: Some(Point {
                        lat: update.latitude_e7 as f64 / 10_000_000.0,
                        lon: update.longitude_e7 as f64 / 10_000_000.0,
                    }),
                    ts: update.ts,
                    accuracy_m: update.accuracy_m,
                    speed_mps: update.speed_mps,
                    provider: String::new(),
                    elapsed_realtime_ns: 0,
                    symbol_style: update.symbol_style,
                    symbol_sidc: update.symbol_sidc.clone(),
                    symbol_icon: update.symbol_icon.clone(),
                };
                let Some(pos) = location.pos.as_ref() else {
                    log::warn!("Network PLI ignored: decoded location has no position");
                    return Ok(ControllerResult::unchanged());
                };

                let now = now_ts().seconds.max(0) as u64;
                if PliFreshness::at(location.ts, now) == PliFreshness::Expired {
                    log::debug!(
                        "Network PLI ignored source={} callsign=\"{}\" sender={} group=\"{}\" reason=expired age={}s",
                        source.wire_name(),
                        location.callsign,
                        short_id(&location.uid),
                        group_name,
                        now.saturating_sub(location.ts)
                    );
                    return Ok(ControllerResult::unchanged());
                }
                let callsign_updated = if !advertised_callsign.is_empty() {
                    self.profile_store.edit(|profile| {
                        let Some(group) = profile
                            .groups
                            .entries
                            .values_mut()
                            .find(|group| group.id == group_id)
                        else {
                            return false;
                        };
                        let Some(member) = group.members.get_mut(&sender_uid) else {
                            return false;
                        };
                        if member.display_name == advertised_callsign {
                            return false;
                        }
                        member.display_name.clone_from(&advertised_callsign);
                        true
                    })
                } else {
                    false
                };
                if callsign_updated {
                    log::info!(
                        "Updated group member callsign from authenticated PLI sender={} callsign={:?}",
                        short_id(&sender_uid),
                        advertised_callsign
                    );
                }
                let activity_updated = {
                    let mut profile = self.profile.write();
                    profile
                        .groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                        .and_then(|group| group.members.get_mut(&sender_uid))
                        .map(|member| {
                            let changed = member.last_seen != Some(now);
                            member.last_seen = Some(now);
                            changed
                        })
                        .unwrap_or(false)
                };
                let member_updated = callsign_updated || activity_updated;
                if self.object_is_newer(&location.uid, location.ts) {
                    let group_added = self
                        .map_state
                        .read()
                        .object_info
                        .write()
                        .add_group(&location.uid, group_id);
                    if group_added {
                        self.persist_object(&location.uid);
                        log::trace!(
                            "Network PLI group association merged sender={} group=\"{}\" reason=older-observation",
                            short_id(&location.uid),
                            group_name
                        );
                        return Ok(ControllerResult {
                            map_changed: false,
                            ui_changed: true,
                        });
                    }
                    return Ok(ControllerResult {
                        map_changed: false,
                        ui_changed: member_updated,
                    });
                }
                let duplicate = self
                    .map_state
                    .read()
                    .object_info
                    .read()
                    .get(&location.uid)
                    .is_some_and(|existing| {
                        existing.updated_at == location.ts
                            && existing.groups.contains(&group_id)
                            && existing.position() == Some((pos.lat, pos.lon))
                    });
                if duplicate {
                    let state = self.map_state.read();
                    state.object_info.write().mark_received(&location.uid, now);
                    state.pli.write().mark_received(&location.uid, now);
                    log::trace!(
                        "Network PLI ignored source={} sender={} group=\"{}\" reason=duplicate-observation",
                        source.wire_name(),
                        short_id(&location.uid),
                        group_name
                    );
                    return Ok(ControllerResult {
                        map_changed: false,
                        ui_changed: true,
                    });
                }
                self.discard_pending_local(&location.uid);

                self.map_state
                    .read()
                    .hidden_feature_uids
                    .write()
                    .remove(&location.uid);

                log::debug!(
                    "Network object accepted source={} action=update kind=pli callsign=\"{}\" sender={} group=\"{}\" message={} lat={:.7} lon={:.7} age={}s bytes={}",
                    source.wire_name(),
                    location.callsign,
                    short_id(&location.uid),
                    group_name,
                    short_binary_id(&env.transport_uid),
                    pos.lat,
                    pos.lon,
                    now.saturating_sub(location.ts),
                    transport_size
                );

                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::PliLocation(PliLocationUpdate {
                        uid: location.uid.clone(),
                        callsign: location.callsign.clone(),
                        lat: pos.lat,
                        lon: pos.lon,
                        ts: location.ts,
                        received_at: now,
                        accuracy: location.accuracy_m,
                        speed_mps: location.speed_mps,
                        provider: None,
                        elapsed_realtime_ns: None,
                        symbol: Some(map::pli::PliSymbolAppearance::from_wire(
                            update.symbol_style,
                            update.symbol_sidc,
                            update.symbol_icon,
                        )),
                    }),
                )?;

                let pli_uid = location.uid.clone();
                let created_at = location.ts;
                let info = MapObjectInfo::pli(
                    location,
                    created_at,
                    sender_uid.clone(),
                    vec![group_id],
                    sender_uid == own_uid,
                    transport_size,
                );
                self.map_state.read().object_info.write().upsert(info);
                self.persist_object(&pli_uid);

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: render.map_changed || member_updated,
                })
            }

            Some(Cmd::SendChatMessage(cmd)) => {
                let message = cmd.message.ok_or(EnvelopeError::InvalidCommand)?;

                self.receive_chat(map, message, &sender_uid, content_clone.sent_at, group_id)
            }

            Some(Cmd::SendPicture(_)) => {
                log::warn!(
                    "Ignoring unsupported picture message={} group=\"{}\" sender={}",
                    short_binary_id(&env.transport_uid),
                    group_name,
                    short_id(&sender_uid)
                );
                Ok(ControllerResult::unchanged())
            }

            Some(Cmd::UpdateStream(cmd)) => {
                let stream = cmd.stream.ok_or(EnvelopeError::InvalidCommand)?;

                self.receive_camera(map, CameraEvent::StreamAnnounce { group_id, stream })
            }

            Some(Cmd::PublishCameraSignal(cmd)) => {
                let signal = cmd.signal.ok_or(EnvelopeError::InvalidCommand)?;

                self.receive_camera(map, CameraEvent::IrohOffer { group_id, signal })
            }

            Some(Cmd::MoveFeature(_)) => {
                log::warn!(
                    "Ignoring legacy move command message={} group=\"{}\"",
                    short_binary_id(&env.transport_uid),
                    group_name,
                );
                Err(EnvelopeError::InvalidCommand.into())
            }

            _ => {
                log::error!("Unknown command: {cmd:?}");
                Err(EnvelopeError::InvalidCommand.into())
            }
        }?;
        result.ui_changed |= member_activity_changed;
        if let Some(notification) = notification
            && self
                .profile
                .read()
                .settings
                .notifications
                .allows(notification.kind)
            && let Some(context) = platform::try_get_platform_context()
        {
            context.notifications.publish(notification);
        }
        Ok(result)
    }
}

impl MapController {
    pub(crate) fn receive_network_control(
        &mut self,
        env: Envelope,
    ) -> Result<ControllerResult, MapError> {
        log::trace!(
            "Network receive entered message={} body={}",
            short_binary_id(&env.transport_uid),
            body_kind(&env)
        );

        if matches!(env.body, Some(Body::ReplayStatus(_))) {
            return Ok(ControllerResult {
                map_changed: false,
                ui_changed: true,
            });
        }

        if let Some(Body::Discovery(payload)) = env.body.as_ref() {
            return self.receive_discovery(payload);
        }

        log::warn!(
            "Dropping unprocessed group envelope={} that bypassed the protocol worker",
            short_binary_id(&env.transport_uid)
        );
        Ok(ControllerResult::unchanged())
    }
}

fn body_kind(env: &Envelope) -> &'static str {
    match env.body.as_ref() {
        Some(Body::Ack(_)) => "ack",

        Some(Body::ReplayStatus(_)) => "replay-status",
        Some(Body::Discovery(_)) => "discovery",
        Some(Body::StaticGroup(_)) => "static-group",
        Some(Body::Transport(_)) => "transport",
        None => "none",
    }
}

impl MapController {
    fn object_is_newer(&self, uid: &str, incoming_timestamp: u64) -> bool {
        self.map_state
            .read()
            .object_info
            .read()
            .get(uid)
            .is_some_and(|info| info.updated_at > incoming_timestamp)
    }
}

fn network_feature_info(
    feature: Feature,
    content: &ApplicationContent,
    group_id: GroupId,
    profile: &ProfileHandle,
    transport_size: usize,
    sender_uid: &str,
) -> MapObjectInfo {
    let own_uid = profile.read().identity.uid.clone();
    MapObjectInfo::feature(
        feature,
        content_timestamp(content),
        sender_uid.to_owned(),
        vec![group_id],
        sender_uid == own_uid,
        transport_size,
    )
}

fn content_timestamp(content: &ApplicationContent) -> u64 {
    content.sent_at
}
