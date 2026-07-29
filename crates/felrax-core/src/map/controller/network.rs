use crate::{
    diagnostics::{feature_kind, short_binary_id, short_id},
    envelope::{EnvelopeError, decrypt_group_envelope, verify_encrypted_content_signature},
    felrax_message::{EncryptedEnvelopeContent, Envelope, command::Cmd, envelope::Body},
    group::{self, decode_group_id, display_group_id},
    map::{
        MapError, MapObjectInfo,
        controller::{
            CameraEvent, CameraReceiver as _, ChatReceiver as _, ControllerResult,
            FeatureReceiver as _, MapController,
        },
        pli::{PliFreshness, PliLocationUpdate},
        renderer::{RenderEvent, RenderReceiver},
    },
    profile::uid_for_public_key,
};
use galileo::Map;
use prost::Message as _;
use zeroize::Zeroizing;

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
        let transport_size = env.encoded_len();
        let Some(group_id) = decode_group_id(&env.group_id) else {
            log::warn!(
                "Dropping network message={} with invalid group ID",
                short_binary_id(&env.transport_uid)
            );
            return Ok(ControllerResult::unchanged());
        };
        let group_label = display_group_id(group_id);

        if group_id == group::UNSET {
            return match env.body {
                Some(Body::Ack(_)) => Ok(ControllerResult::unchanged()),
                _ => {
                    log::warn!(
                        "Dropping invalid unset-group message={}",
                        short_binary_id(&env.transport_uid)
                    );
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
        if !matches!(env.body, Some(Body::Encrypted(_))) {
            log::warn!(
                "Dropping plaintext network message={} group=\"{}\"",
                short_binary_id(&env.transport_uid),
                group_name
            );
            return Ok(ControllerResult::unchanged());
        }

        let passphrase = Zeroizing::new(receive_group.passphrase.clone());
        drop(profile);
        let content = match decrypt_group_envelope(&env, &passphrase) {
            Ok(content) => content,
            Err(error) => {
                log::warn!(
                    "Dropping network message={} group=\"{}\" after decryption failure: {}",
                    short_binary_id(&env.transport_uid),
                    group_name,
                    error
                );
                return Ok(ControllerResult::unchanged());
            }
        };

        let signer = match verify_encrypted_content_signature(&content, env.version, &env.group_id)
        {
            Ok(signer) => signer,
            Err(error) => {
                log::warn!(
                    "Dropping network message={} group=\"{}\" after signature verification failure: {}",
                    short_binary_id(&env.transport_uid),
                    group_name,
                    error
                );
                return Ok(ControllerResult::unchanged());
            }
        };

        let sender_uid = uid_for_public_key(&signer);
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
        match cmd.cmd {
            Some(Cmd::AddFeature(add)) => {
                let mut feature = add.feature.ok_or(EnvelopeError::MissingFeature)?;
                crate::text::normalize_feature_text(&mut feature);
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
                let mut feature = update.feature.ok_or(EnvelopeError::MissingFeature)?;
                crate::text::normalize_feature_text(&mut feature);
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

            Some(Cmd::RemoveFeature(rem)) => {
                if self.object_is_newer(&rem.uid, content_timestamp(&content_clone)) {
                    return Ok(ControllerResult::unchanged());
                }
                self.discard_pending_local(&rem.uid);
                log::debug!(
                    "Network object accepted source=network action=remove object={} sender={} group=\"{}\" message={} bytes={}",
                    short_id(&rem.uid),
                    short_id(&sender_uid),
                    group_name,
                    short_binary_id(&env.transport_uid),
                    transport_size
                );
                let result = self.remove_feature(map, rem.uid.clone(), false)?;
                self.map_state.read().object_info.write().remove(&rem.uid);
                self.remove_persisted_object(&rem.uid);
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
                let location = crate::felrax_message::Pli {
                    uid: sender_uid.clone(),
                    callsign: location.callsign,
                    pos: Some(crate::felrax_message::Point {
                        lat: location.latitude_e7 as f64 / 10_000_000.0,
                        lon: location.longitude_e7 as f64 / 10_000_000.0,
                    }),
                    ts: location.ts,
                };
                let pos = location.pos.as_ref().expect("PLI position was constructed");

                let now = crate::time::now_ts().seconds.max(0) as u64;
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

            _ => {
                log::error!("Unknown command: {:?}", cmd.cmd);
                Err(EnvelopeError::InvalidCommand.into())
            }
        }
    }
}

fn body_kind(env: &Envelope) -> &'static str {
    match env.body.as_ref() {
        Some(Body::Ack(_)) => "ack",
        Some(Body::Encrypted(_)) => "encrypted",
        Some(Body::ReplayStatus(_)) => "replay-status",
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
    feature: crate::felrax_message::Feature,
    content: &EncryptedEnvelopeContent,
    group_id: crate::group::GroupId,
    profile: &crate::profile::ProfileHandle,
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

fn content_timestamp(content: &EncryptedEnvelopeContent) -> u64 {
    content.sent_at
}
