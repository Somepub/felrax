//! Network event handling for map controller.

use crate::map;
use crate::{
    camera::stream_announcement_is_fresh,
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
    network::monitor::NetworkIngressSource,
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
        let total_started = web_time::Instant::now();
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
        if let Some(profile) = self.profile.try_read() {
            self.own_uid.clone_from(&profile.identity.uid);
            self.notification_settings
                .clone_from(&profile.settings.notifications);
        }
        let own_uid = self.own_uid.clone();
        let content_clone = content.clone();
        let should_notify = !self_sender && matches!(source, NetworkIngressSource::Stream);
        let camera_message = matches!(
            content
                .command
                .as_ref()
                .and_then(|command| command.cmd.as_ref()),
            Some(Cmd::UpdateStream(_) | Cmd::PublishCameraSignal(_))
        );
        let context_started = web_time::Instant::now();
        let notification_group_name = {
            self.profile
                .try_read()
                .and_then(|profile| {
                    profile
                        .groups
                        .name_for_id(group_id)
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| group_name.clone())
        };
        let message_id = short_binary_id(&env.transport_uid);
        let sender_callsign = group_member_callsign(&self.profile, group_id, &sender_uid);
        let sender_label = sender_callsign.as_deref().unwrap_or("Group member");
        let context_us = context_started.elapsed().as_micros();
        let mut notification = None;
        let cmd = content.command.ok_or(EnvelopeError::InvalidBody)?;
        let cmd = match cmd.cmd {
            Some(Cmd::MoveFeature(moved)) => {
                let feature = self
                    .selection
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
        let handler_started = web_time::Instant::now();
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
                    .selection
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

                if should_notify {
                    notification = Some(map_feature_notification(
                        &message_id,
                        "New",
                        &feature,
                        &notification_group_name,
                        sender_label,
                        content_timestamp(&content_clone),
                    ));
                }

                let info = network_feature_info(
                    feature.clone(),
                    &content_clone,
                    group_id,
                    &own_uid,
                    transport_size,
                    &sender_uid,
                    sender_callsign.as_deref(),
                );
                let feature_uid = feature.uid.clone();
                let result = self.receive_feature(map, feature, false)?;
                self.selection.object_info.write().upsert(info);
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
                    .selection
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

                if should_notify {
                    notification = Some(map_feature_notification(
                        &message_id,
                        "Updated",
                        &feature,
                        &notification_group_name,
                        sender_label,
                        content_timestamp(&content_clone),
                    ));
                }

                let info = network_feature_info(
                    feature.clone(),
                    &content_clone,
                    group_id,
                    &own_uid,
                    transport_size,
                    &sender_uid,
                    sender_callsign.as_deref(),
                );
                let feature_uid = feature.uid.clone();
                let result = self.receive_feature(map, feature, false)?;
                self.selection.object_info.write().upsert(info);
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

                let removed_description = {
                    let objects = self.selection.object_info.read();
                    rem.uids.iter().find_map(|uid| {
                        objects.get(uid).and_then(|info| match &info.payload {
                            MapObjectPayload::Feature(feature) => {
                                Some(map_feature_description(feature).0)
                            }
                            _ => None,
                        })
                    })
                };
                let timestamp = content_timestamp(&content_clone);
                let mut result = ControllerResult::unchanged();
                let mut removed = 0;
                for uid in rem.uids.into_iter().collect::<BTreeSet<_>>() {
                    if self.object_is_newer(&uid, timestamp) {
                        continue;
                    }
                    self.removed_object_timestamps
                        .insert(uid.clone(), timestamp);
                    self.discard_pending_local(&uid);
                    let exists = self.selection.object_info.read().get(&uid).is_some();
                    if !exists {
                        continue;
                    }
                    result.merge(self.remove_feature(map, uid.clone(), false)?);
                    self.selection.object_info.write().remove(&uid);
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
                if removed > 0 && should_notify {
                    let removed_description =
                        removed_description.unwrap_or_else(|| "map object".to_owned());
                    notification = Some(NotificationEvent {
                        id: format!("map-object:{message_id}"),
                        kind: NotificationKind::MapObject,
                        title: format!("Removed {removed_description}"),
                        body: format!(
                            "{sender_label} removed {} from {notification_group_name}",
                            notification_object_noun(&removed_description)
                        ),
                        created_at: timestamp,
                    });
                }
                Ok(result)
            }

            Some(Cmd::UpdatePli(update)) => {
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
                    sender_callsign
                        .clone()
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
                    course_degrees: update.course_degrees,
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
                    .selection
                    .object_info
                    .read()
                    .get(&location.uid)
                    .is_some_and(|existing| {
                        existing.updated_at == location.ts
                            && existing.groups.contains(&group_id)
                            && matches!(
                                &existing.payload,
                                MapObjectPayload::Pli(existing_pli) if existing_pli == &location
                            )
                    });
                if duplicate {
                    self.selection
                        .object_info
                        .write()
                        .mark_received(&location.uid, now);
                    let state = self.map_state.read();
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

                self.selection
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
                        course_degrees: location.course_degrees,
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
                // Historical arrival is not a new fix. Keep sender event time
                // for the object while received_at above records local observation.
                let created_at = location.ts;
                let info = MapObjectInfo::pli(
                    location,
                    created_at,
                    sender_uid.clone(),
                    vec![group_id],
                    sender_uid == own_uid,
                    transport_size,
                );
                self.selection.object_info.write().upsert(info);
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

                if should_notify
                    && stream.active
                    && !stream.lease_renewal
                    && stream_announcement_is_fresh(
                        content_clone.sent_at,
                        now_ts().seconds.max(0) as u64,
                    )
                {
                    notification = Some(NotificationEvent {
                        id: format!("video-stream:{message_id}"),
                        kind: NotificationKind::VideoStream,
                        title: "Video stream available".to_owned(),
                        body: format!("Stream from {sender_label} in {notification_group_name}"),
                        created_at: content_timestamp(&content_clone),
                    });
                }

                self.receive_camera(
                    map,
                    CameraEvent::StreamAnnounce {
                        group_id,
                        stream,
                        callsign: sender_label.to_owned(),
                        sent_at: content_clone.sent_at,
                    },
                )
            }

            Some(Cmd::PublishCameraSignal(cmd)) => {
                let signal = cmd.signal.ok_or(EnvelopeError::InvalidCommand)?;

                self.receive_camera(
                    map,
                    CameraEvent::IrohOffer {
                        group_id,
                        signal,
                        callsign: sender_label.to_owned(),
                    },
                )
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
        let handler_us = handler_started.elapsed().as_micros();
        result.ui_changed |= member_activity_changed;
        let notification_started = web_time::Instant::now();
        if let Some(notification) = notification
            && self.notification_settings.allows(notification.kind)
            && let Some(context) = platform::try_get_platform_context()
        {
            context.notifications.publish(notification);
        }
        let notification_us = notification_started.elapsed().as_micros();
        let total_us = total_started.elapsed().as_micros();
        if camera_message && total_us >= 10_000 {
            log::warn!(
                "Felrax camera event stages context_us={} handler_us={} notification_us={} total_us={}",
                context_us,
                handler_us,
                notification_us,
                total_us
            );
        }
        Ok(result)
    }
}

fn group_member_callsign(
    profile: &ProfileHandle,
    group_id: GroupId,
    device_id: &str,
) -> Option<String> {
    profile.try_read().and_then(|profile| {
        profile
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
            .and_then(|group| group.members.get(device_id))
            .map(|member| member.display_name.trim().to_owned())
            .filter(|callsign| !callsign.is_empty())
    })
}

fn map_feature_notification(
    message_id: &str,
    action: &str,
    feature: &Feature,
    group_name: &str,
    sender_callsign: &str,
    created_at: u64,
) -> NotificationEvent {
    let (description, detail) = map_feature_description(feature);
    let verb = action_lower(action);
    let preposition = if action == "New" { "to" } else { "in" };
    let mut object = notification_object_noun(&description);
    if let Some(detail) = detail {
        object.push(' ');
        object.push_str(&detail);
    }
    NotificationEvent {
        id: format!("map-object:{message_id}"),
        kind: NotificationKind::MapObject,
        title: format!("{action} {description}"),
        body: format!("{sender_callsign} {verb} {object} {preposition} {group_name}"),
        created_at,
    }
}

fn notification_object_noun(description: &str) -> String {
    let article = if matches!(description, "icon" | "image" | "ellipse") {
        "an"
    } else {
        "a"
    };
    format!("{article} {description}")
}

fn action_lower(action: &str) -> &'static str {
    match action {
        "New" => "added",
        "Updated" => "updated",
        _ => "changed",
    }
}

fn map_feature_description(feature: &Feature) -> (String, Option<String>) {
    use crate::felrax_message::{drawing, feature::Geom};

    match feature.geom.as_ref() {
        Some(Geom::Dot(_)) => ("marker".to_owned(), None),
        Some(Geom::Rectangle(_)) => ("rectangle".to_owned(), None),
        Some(Geom::Circle(_)) => ("circle".to_owned(), None),
        Some(Geom::Text(text)) => (
            "text label".to_owned(),
            nonempty_notification_detail(&text.value),
        ),
        Some(Geom::Milsymbol(symbol)) => (
            "MIL symbol".to_owned(),
            symbol
                .text_fields
                .get("unique_designation")
                .and_then(|value| nonempty_notification_detail(value)),
        ),
        Some(Geom::Milgraphic(_)) => ("MIL graphic".to_owned(), None),
        Some(Geom::PhosphorIcon(icon)) => (
            "icon".to_owned(),
            nonempty_notification_detail(if icon.label.trim().is_empty() {
                &icon.name
            } else {
                &icon.label
            }),
        ),
        Some(Geom::Image(image)) => (
            "image".to_owned(),
            nonempty_notification_detail(&image.title),
        ),
        Some(Geom::Drawing(drawing_feature)) => {
            let kind = match drawing::Kind::try_from(drawing_feature.kind).ok() {
                Some(drawing::Kind::Ellipse) => "ellipse",
                Some(drawing::Kind::Shape) => "shape",
                Some(drawing::Kind::Freehand) => "freehand drawing",
                Some(drawing::Kind::Line) => "line",
                _ => "drawing",
            };
            (kind.to_owned(), None)
        }
        None => ("map object".to_owned(), None),
    }
}

fn nonempty_notification_detail(value: &str) -> Option<String> {
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if value.is_empty() {
        return None;
    }
    let mut chars = value.chars();
    let detail = chars.by_ref().take(100).collect::<String>();
    Some(if chars.next().is_some() {
        format!("\"{detail}...\"")
    } else {
        format!("\"{detail}\"")
    })
}

impl MapController {
    pub(crate) fn receive_network_control(
        &mut self,
        env: Envelope,
        source: NetworkIngressSource,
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
            return self.receive_discovery(payload, source);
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
        self.removed_object_timestamps
            .get(uid)
            .is_some_and(|timestamp| *timestamp >= incoming_timestamp)
            || self
                .selection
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
    own_uid: &str,
    transport_size: usize,
    sender_uid: &str,
    sender_callsign: Option<&str>,
) -> MapObjectInfo {
    let mut info = MapObjectInfo::feature(
        feature,
        content_timestamp(content),
        sender_uid.to_owned(),
        vec![group_id],
        sender_uid == own_uid,
        transport_size,
    );
    info.sender_callsign = sender_callsign
        .map(str::trim)
        .filter(|callsign| !callsign.is_empty())
        .map(str::to_owned);
    info
}

fn content_timestamp(content: &ApplicationContent) -> u64 {
    content.sent_at
}
