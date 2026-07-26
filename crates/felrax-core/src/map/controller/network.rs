use crate::{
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
            "receive_network uid={:?} group={:?} body={:?}",
            env.transport_uid,
            env.group_id,
            env.body.as_ref()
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
                "Dropping envelope uid={:?} with invalid group id",
                env.transport_uid
            );
            return Ok(ControllerResult::unchanged());
        };
        let group_label = display_group_id(group_id);

        if group_id == group::UNSET {
            return match env.body {
                Some(Body::Ack(_)) => Ok(ControllerResult::unchanged()),
                _ => {
                    log::warn!(
                        "Dropping invalid unset-group envelope uid={:?}",
                        env.transport_uid
                    );
                    Ok(ControllerResult::unchanged())
                }
            };
        }

        let profile = self.profile.read();
        let Some(receive_group) = profile.groups.receive_group(group_id) else {
            log::debug!(
                "receive_network dropped uid={:?} unknown or disabled group={}",
                env.transport_uid,
                group_label
            );
            return Ok(ControllerResult::unchanged());
        };
        if !matches!(env.body, Some(Body::Encrypted(_))) {
            log::warn!(
                "Dropping plaintext network envelope uid={:?} group={}",
                env.transport_uid,
                group_label
            );
            return Ok(ControllerResult::unchanged());
        }
        let passphrase = Zeroizing::new(receive_group.passphrase.clone());
        drop(profile);
        let content = match decrypt_group_envelope(&env, &passphrase) {
            Ok(content) => content,
            Err(error) => {
                log::warn!(
                    "Dropping envelope uid={:?} group={} after decryption failure: {}",
                    env.transport_uid,
                    group_label,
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
                    "Dropping envelope uid={:?} group={} after signature verification failure: {}",
                    env.transport_uid,
                    group_label,
                    error
                );
                return Ok(ControllerResult::unchanged());
            }
        };
        let sender_uid = uid_for_public_key(&signer);
        if !self.replay_guard.accept(group_id, signer, content.sequence) {
            log::warn!(
                "Dropping replayed or stale envelope uid={:?} group={} sequence={}",
                env.transport_uid,
                group_label,
                content.sequence
            );
            return Ok(ControllerResult::unchanged());
        }

        let content_clone = content.clone();
        let cmd = content.command.ok_or(EnvelopeError::InvalidBody)?;

        match cmd.cmd {
            Some(Cmd::AddFeature(add)) => {
                let feature = add.feature.ok_or(EnvelopeError::MissingFeature)?;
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
                    log::debug!("Ignoring locally hidden feature uid={}", feature.uid);
                    return Ok(ControllerResult::unchanged());
                }

                log::debug!(
                    "receive_network AddFeature uid={} geom={:?}",
                    feature.uid,
                    feature.geom.as_ref()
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
                let feature = update.feature.ok_or(EnvelopeError::MissingFeature)?;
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
                        "Ignoring update for locally hidden feature uid={}",
                        feature.uid
                    );
                    return Ok(ControllerResult::unchanged());
                }

                log::debug!(
                    "receive_network UpdateFeature uid={} geom={:?}",
                    feature.uid,
                    feature.geom.as_ref()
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
                let result = self.remove_feature(map, rem.uid.clone(), false)?;
                self.map_state.read().object_info.write().remove(&rem.uid);
                self.remove_persisted_object(&rem.uid);
                Ok(result)
            }

            Some(Cmd::UpdatePli(update)) => {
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
                        "Ignoring expired PLI uid={} age={}s",
                        location.uid,
                        now.saturating_sub(location.ts)
                    );
                    return Ok(ControllerResult::unchanged());
                }
                if self.object_is_newer(&location.uid, location.ts) {
                    return Ok(ControllerResult::unchanged());
                }
                self.discard_pending_local(&location.uid);

                let own_uid = &self.profile.read().identity.uid;
                if location.uid == *own_uid {
                    return Ok(ControllerResult::unchanged());
                }

                if self
                    .map_state
                    .read()
                    .hidden_object_uids
                    .read()
                    .contains(&location.uid)
                {
                    log::debug!("Ignoring locally hidden PLI uid={}", location.uid);
                    return Ok(ControllerResult::unchanged());
                }

                log::debug!(
                    "receive_network UpdatePli uid={} callsign={} lat={} lon={}",
                    location.uid,
                    location.callsign,
                    pos.lat,
                    pos.lon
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
                    "Ignoring unsupported SendPicture message uid={:?}",
                    env.transport_uid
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
