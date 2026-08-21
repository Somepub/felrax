use crate::{
    diagnostics::{feature_kind, short_binary_id, short_id},
    envelope::{EnvelopeError, builder},
    felrax_message::{
        ApplicationContent, Envelope, Feature, GroupMemberRole, MlsMessageKind, Pli, Point,
        UpdateFeature, command::Cmd, envelope::Body,
    },
    group::{
        self, GroupId, GroupMember, MemberRole, MemberStatus, MembershipError, decode_group_id,
        display_group_id, mls,
    },
    map::{
        MapError, MapObjectInfo, MapObjectPayload,
        controller::{
            CameraEvent, CameraReceiver as _, ChatReceiver as _, ControllerResult,
            FeatureReceiver as _, MapController,
        },
        pli::{PliFreshness, PliLocationUpdate},
        renderer::{RenderEvent, RenderReceiver},
    },
    profile::ProfileHandle,
    text::normalize_feature_text,
    time::{self, now_ts},
};
use galileo::Map;
use prost::Message as _;
use std::collections::BTreeSet;

const MAX_REMOVE_IDS_PER_COMMAND: usize = 3;

pub trait NetworkReceiver {
    fn receive_network(
        &mut self,
        map: &mut Map,
        env: Envelope,
    ) -> Result<ControllerResult, MapError>;
}

impl NetworkReceiver for MapController {
    fn receive_network(
        &mut self,
        map: &mut Map,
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

        let transport_size = env.encoded_len();

        let group_id = decode_group_id(&env.group_id).or_else(|| {
            let Body::Mls(payload) = env.body.as_ref()? else {
                return None;
            };

            mls::message_group_id(&payload.message).ok()
        });

        let Some(group_id) = group_id else {
            log::warn!(
                "Dropping network message={} with invalid group ID",
                short_binary_id(&env.transport_uid)
            );

            return Ok(ControllerResult::unchanged());
        };

        let group_label = display_group_id(group_id);

        if let Some(Body::Ack(ack)) = env.body.as_ref() {
            if !ack.ok && group_id != group::UNSET {
                let result = self
                    .profile_store
                    .edit(|profile| mls::clear_pending_commit(&mut profile.identity, group_id));

                if let Err(error) = result {
                    log::error!("Unable to roll back rejected MLS commit: {error}");
                } else {
                    group::discovery::discard_pending_invites(group_id);

                    log::warn!(
                        "The network rejected a conflicting MLS commit; \
                     local pending state was rolled back"
                    );
                }
            }

            return Ok(ControllerResult::unchanged());
        }

        if group_id == group::UNSET {
            log::warn!(
                "Dropping invalid unset-group message={}",
                short_binary_id(&env.transport_uid)
            );

            return Ok(ControllerResult::unchanged());
        }

        if let Some(Body::Mls(payload)) = env.body.as_ref()
            && MlsMessageKind::try_from(payload.kind).ok() == Some(MlsMessageKind::MlsWelcome)
        {
            let local_device_id = self.profile.read().identity.device_id().to_owned();
            if payload.target_device_id != local_device_id {
                return Ok(ControllerResult::unchanged());
            }
            let metadata = payload
                .welcome_metadata
                .as_ref()
                .ok_or(EnvelopeError::InvalidBody)?;
            let joined = self.profile_store.edit(|profile| -> anyhow::Result<()> {
                let state = mls::join_group(&mut profile.identity, &payload.message)?;
                if state.group_id != group_id {
                    anyhow::bail!("MLS Welcome Group ID mismatch");
                }
                let id =
                    profile
                        .groups
                        .add_with_id(group_id, metadata.name.clone(), &profile.identity);
                let joined = profile
                    .groups
                    .entries
                    .values_mut()
                    .find(|group| group.id == id)
                    .ok_or_else(|| anyhow::anyhow!("joined group was not created"))?;
                joined.key_epoch = state.epoch;
                joined.owner_device_id.clone_from(&metadata.owner_device_id);
                joined.members.clear();
                for member in &metadata.members {
                    let signing_public_key: [u8; 32] = member
                        .signing_public_key
                        .as_slice()
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("invalid signing key in Welcome metadata"))?;
                    let encryption_public_key: [u8; 32] = member
                        .encryption_public_key
                        .as_slice()
                        .try_into()
                        .map_err(|_| {
                            anyhow::anyhow!("invalid encryption key in Welcome metadata")
                        })?;
                    let role = match GroupMemberRole::try_from(member.role).ok() {
                        Some(GroupMemberRole::GroupOwner) => MemberRole::Owner,
                        Some(GroupMemberRole::GroupAdmin) => MemberRole::Admin,
                        Some(GroupMemberRole::GroupObserver) => MemberRole::Observer,
                        _ => MemberRole::Member,
                    };
                    joined.add_or_update_member(GroupMember {
                        device_id: member.device_id.clone(),
                        display_name: member.display_name.clone(),
                        signing_public_key,
                        encryption_public_key,
                        role,
                        status: MemberStatus::Active,
                        joined_at: member.joined_at,
                        invite_id: None,
                        revoked_at: None,
                        last_seen: None,
                    });
                }
                Ok(())
            });
            return match joined {
                Ok(()) => Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                }),
                Err(error) => {
                    log::warn!("Dropping invalid MLS Welcome: {error}");
                    Ok(ControllerResult::unchanged())
                }
            };
        }

        let profile = self.profile.read();
        let Some(receive_group) = profile.groups.receive_group(group_id) else {
            log::debug!(
                "Network message dropped message={} reason=unknown-or-disabled-group group_id={}",
                short_binary_id(&env.transport_uid),
                group_label
            );
            return Ok(ControllerResult::unchanged());
        };

        let group_name = receive_group.name.clone();
        let Some(Body::Mls(payload)) = env.body.as_ref() else {
            log::warn!(
                "Dropping non-MLS group message={} group=\"{}\"",
                short_binary_id(&env.transport_uid),
                group_name
            );
            return Ok(ControllerResult::unchanged());
        };
        let kind = MlsMessageKind::try_from(payload.kind).unwrap_or(MlsMessageKind::Unspecified);
        drop(profile);

        if kind == MlsMessageKind::MlsCommit {
            let result = self.profile_store.edit(|profile| {
                let authorized_managers = profile
                    .groups
                    .entries
                    .values()
                    .find(|group| group.id == group_id)
                    .map(|group| {
                        group
                            .members
                            .values()
                            .filter(|member| {
                                member.status == MemberStatus::Active
                                    && member.role.can_manage_members()
                            })
                            .map(|member| member.device_id.clone())
                            .collect::<std::collections::BTreeSet<_>>()
                    })
                    .unwrap_or_default();
                let state = mls::apply_commit(
                    &mut profile.identity,
                    group_id,
                    &payload.message,
                    |device_id| authorized_managers.contains(device_id),
                )?;
                if let Some(group) = profile
                    .groups
                    .entries
                    .values_mut()
                    .find(|group| group.id == group_id)
                {
                    group.key_epoch = state.epoch;
                    if state.removed {
                        group.enabled = false;
                        group.send = false;
                        group.receive = false;
                    } else {
                        let roster = state
                            .member_device_ids
                            .iter()
                            .collect::<std::collections::BTreeSet<_>>();
                        for member in group.members.values_mut() {
                            if member.status != MemberStatus::Revoked
                                && !roster.contains(&member.device_id)
                            {
                                member.status = MemberStatus::Revoked;
                                member.revoked_at = Some(time::now_ts().seconds.max(0) as u64);
                            }
                        }
                        for device_id in &state.member_device_ids {
                            if !group.members.contains_key(device_id) {
                                group.add_or_update_member(GroupMember {
                                    device_id: device_id.clone(),
                                    display_name: device_id.chars().take(10).collect(),
                                    signing_public_key: [0; 32],
                                    encryption_public_key: [0; 32],
                                    role: MemberRole::Member,
                                    status: MemberStatus::Pending,
                                    joined_at: time::now_ts().seconds.max(0) as u64,
                                    invite_id: None,
                                    revoked_at: None,
                                    last_seen: None,
                                });
                            }
                        }
                    }
                }
                anyhow::Ok(state)
            });
            return match result {
                Ok(state) => {
                    let accepted_invites = group::discovery::commit_accepted(&payload.message);
                    if !accepted_invites.is_empty() {
                        self.profile_store.edit(|profile| {
                            let Some(group) = profile
                                .groups
                                .entries
                                .values_mut()
                                .find(|group| group.id == group_id)
                            else {
                                return;
                            };
                            for invite in accepted_invites {
                                for member in invite.members.into_values() {
                                    group.add_or_update_member(member);
                                }
                            }
                        });
                    }
                    log::trace!(
                        "Applied MLS commit group=\"{}\" epoch={} removed={}",
                        group_name,
                        state.epoch,
                        state.removed
                    );
                    Ok(ControllerResult {
                        map_changed: false,
                        ui_changed: true,
                    })
                }
                Err(error) => {
                    log::warn!(
                        "Dropping invalid MLS commit group=\"{}\": {}",
                        group_name,
                        error
                    );
                    Ok(ControllerResult::unchanged())
                }
            };
        }
        if kind != MlsMessageKind::MlsApplication {
            log::warn!(
                "Dropping unexpected MLS message={} kind={:?} group=\"{}\"",
                short_binary_id(&env.transport_uid),
                kind,
                group_name
            );
            return Ok(ControllerResult::unchanged());
        }

        let application = self.profile_store.edit(|profile| {
            mls::process_application_message(&mut profile.identity, group_id, &payload.message)
        });
        let application = match application {
            Ok(application) => application,
            Err(error) => {
                if matches!(
                    error.downcast_ref::<mls_rs::error::MlsError>(),
                    Some(mls_rs::error::MlsError::CantProcessMessageFromSelf)
                ) {
                    log::debug!(
                        "Ignoring echoed/replayed local MLS application message={} group=\"{}\"",
                        short_binary_id(&env.transport_uid),
                        group_name
                    );
                    return Ok(ControllerResult::unchanged());
                }
                log::warn!(
                    "Dropping network message={} group=\"{}\" after MLS processing failure: {}",
                    short_binary_id(&env.transport_uid),
                    group_name,
                    error
                );
                return Ok(ControllerResult::unchanged());
            }
        };
        let content = match ApplicationContent::decode(application.plaintext.as_slice()) {
            Ok(content) => content,
            Err(error) => {
                log::warn!(
                    "Dropping network message={} group=\"{}\" with invalid application content: {}",
                    short_binary_id(&env.transport_uid),
                    group_name,
                    error
                );
                return Ok(ControllerResult::unchanged());
            }
        };

        let signer = application.sender_public_key;
        let sender_uid = application.sender_device_id.clone();
        let sender_is_bound_to_mls = self.profile.read().groups.entries.values().any(|group| {
            group.id == group_id
                && group
                    .members
                    .get(&application.sender_device_id)
                    .is_some_and(|member| {
                        member.status == MemberStatus::Active && member.signing_public_key == signer
                    })
        });
        if !sender_is_bound_to_mls {
            log::warn!(
                "Dropping MLS application from device={} because its command signature is not bound to that group member",
                application.sender_device_id
            );
            return Ok(ControllerResult::unchanged());
        }
        let seen_at = now_ts().seconds.max(0) as u64;
        self.profile_store.edit(|profile| {
            if let Some(member) = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
                .and_then(|group| group.members.get_mut(&application.sender_device_id))
            {
                member.last_seen = Some(seen_at);
            }
        });
        let self_sender = self.profile.read().identity.owns_public_key(&signer);
        if !self.replay_guard.accept(group_id, signer, content.sequence) {
            log::warn!(
                "Dropping replayed or stale network message={} group=\"{}\" sequence={}",
                short_binary_id(&env.transport_uid),
                group_name,
                content.sequence
            );
            return Ok(ControllerResult::unchanged());
        }

        let content_clone = content.clone();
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
        match cmd {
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
                    .hidden_object_uids
                    .read()
                    .contains(&feature.uid)
                {
                    log::debug!(
                        "Network object ignored source=network action=add kind={} object={} group=\"{}\" reason=locally-hidden",
                        feature_kind(&feature),
                        short_id(&feature.uid),
                        group_name
                    );
                    return Ok(ControllerResult::unchanged());
                }

                log::debug!(
                    "Network object accepted source=network action=add kind={} object={} sender={} group=\"{}\" message={} bytes={}",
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
                    .hidden_object_uids
                    .read()
                    .contains(&feature.uid)
                {
                    log::debug!(
                        "Network object ignored source=network action=update kind={} object={} group=\"{}\" reason=locally-hidden",
                        feature_kind(&feature),
                        short_id(&feature.uid),
                        group_name
                    );
                    return Ok(ControllerResult::unchanged());
                }

                log::debug!(
                    "Network object accepted source=network action=update kind={} object={} sender={} group=\"{}\" message={} bytes={}",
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
                    "Network objects accepted source=network action=remove objects={} sender={} group=\"{}\" message={} bytes={}",
                    removed,
                    short_id(&sender_uid),
                    group_name,
                    short_binary_id(&env.transport_uid),
                    transport_size
                );
                Ok(result)
            }

            Some(Cmd::UpdatePli(update)) => {
                if self_sender {
                    log::trace!(
                        "Ignoring self-originated PLI message={}",
                        short_binary_id(&env.transport_uid)
                    );
                    return Ok(ControllerResult::unchanged());
                }

                let location = update.location.ok_or(EnvelopeError::InvalidCommand)?;
                let callsign = self
                    .profile
                    .read()
                    .groups
                    .entries
                    .values()
                    .find(|group| group.id == group_id)
                    .and_then(|group| group.members.get(&sender_uid))
                    .map(|member| member.display_name.clone())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| sender_uid.chars().take(10).collect());
                let location = Pli {
                    uid: sender_uid.clone(),
                    callsign,
                    pos: Some(Point {
                        lat: location.latitude_e7 as f64 / 10_000_000.0,
                        lon: location.longitude_e7 as f64 / 10_000_000.0,
                    }),
                    ts: location.ts,
                };
                let pos = location.pos.as_ref().expect("PLI position was constructed");

                let now = now_ts().seconds.max(0) as u64;
                if PliFreshness::at(location.ts, now) == PliFreshness::Expired {
                    log::debug!(
                        "Network PLI ignored source=network callsign=\"{}\" sender={} group=\"{}\" reason=expired age={}s",
                        location.callsign,
                        short_id(&location.uid),
                        group_name,
                        now.saturating_sub(location.ts)
                    );
                    return Ok(ControllerResult::unchanged());
                }
                if self.object_is_newer(&location.uid, location.ts) {
                    return Ok(ControllerResult::unchanged());
                }
                self.discard_pending_local(&location.uid);

                if self
                    .map_state
                    .read()
                    .hidden_object_uids
                    .read()
                    .contains(&location.uid)
                {
                    log::debug!(
                        "Network PLI ignored source=network callsign=\"{}\" sender={} group=\"{}\" reason=locally-hidden",
                        location.callsign,
                        short_id(&location.uid),
                        group_name
                    );
                    return Ok(ControllerResult::unchanged());
                }

                log::debug!(
                    "Network object accepted source=network action=update kind=pli callsign=\"{}\" sender={} group=\"{}\" message={} lat={:.7} lon={:.7} age={}s bytes={}",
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
                    }),
                )?;

                let own_uid = self.profile.read().identity.uid.clone();
                let pli_uid = location.uid.clone();
                let info = MapObjectInfo::pli(
                    location,
                    content_timestamp(&content_clone),
                    sender_uid.clone(),
                    vec![group_id],
                    sender_uid == own_uid,
                    transport_size,
                );
                self.map_state.read().object_info.write().upsert(info);
                self.persist_object(&pli_uid);

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: render.map_changed,
                })
            }

            Some(Cmd::SendChatMessage(cmd)) => {
                let message = cmd.message.ok_or(EnvelopeError::InvalidCommand)?;

                self.receive_chat(map, message, &sender_uid)
            }

            Some(Cmd::SendPicture(_)) => {
                // Picture transport is not rendered yet. Historical replay can legitimately
                // contain these messages, so ignoring one must not terminate the runtime thread.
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

            Some(Cmd::PublishWebrtcSignal(cmd)) => {
                let signal = cmd.signal.ok_or(EnvelopeError::InvalidCommand)?;

                self.receive_camera(map, CameraEvent::WebRtcSignal { group_id, signal })
            }

            Some(Cmd::SetGroupMemberRole(cmd)) => {
                let role = match GroupMemberRole::try_from(cmd.role).ok() {
                    Some(GroupMemberRole::GroupAdmin) => MemberRole::Admin,
                    Some(GroupMemberRole::GroupObserver) => MemberRole::Observer,
                    Some(GroupMemberRole::GroupMember) => MemberRole::Member,
                    _ => {
                        log::warn!("Dropping invalid group member role update");
                        return Ok(ControllerResult::unchanged());
                    }
                };
                let updated = self.profile_store.edit(|profile| {
                    let group = profile
                        .groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                        .ok_or(MembershipError::MemberNotFound)?;
                    group.set_member_role(&application.sender_device_id, &cmd.device_id, role)
                });
                if let Err(error) = updated {
                    log::warn!("Dropping unauthorized group member role update: {error}");
                    return Ok(ControllerResult::unchanged());
                }
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            Some(Cmd::MoveFeature(_)) => unreachable!("move was normalized to an update"),

            _ => {
                log::error!("Unknown command: {cmd:?}");
                Err(EnvelopeError::InvalidCommand.into())
            }
        }
    }
}

fn body_kind(env: &Envelope) -> &'static str {
    match env.body.as_ref() {
        Some(Body::Ack(_)) => "ack",

        Some(Body::Mls(payload)) => match MlsMessageKind::try_from(payload.kind).ok() {
            Some(MlsMessageKind::MlsApplication) => "mls-application",
            Some(MlsMessageKind::MlsCommit) => "mls-commit",
            Some(MlsMessageKind::MlsWelcome) => "mls-welcome",
            _ => "mls-unknown",
        },

        Some(Body::ReplayStatus(_)) => "replay-status",
        Some(Body::Discovery(_)) => "discovery",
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
