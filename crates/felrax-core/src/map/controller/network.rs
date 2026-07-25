use crate::{
    envelope::{EnvelopeError, decrypt_group_envelope},
    felrax_message::{Envelope, command::Cmd, envelope::Body},
    group,
    map::{
        MapError, MapObjectInfo,
        controller::{
            CameraEvent, CameraReceiver as _, ChatReceiver as _, ControllerResult,
            FeatureReceiver as _, MapController,
        },
        pli::{PliFreshness, PliLocationUpdate},
        renderer::{RenderEvent, RenderReceiver},
    },
};
use galileo::Map;
use prost::Message as _;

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
        mut env: Envelope,
    ) -> Result<ControllerResult, MapError> {
        log::trace!(
            "receive_network uid={} group={} body={:?}",
            env.uid,
            env.group,
            env.body.as_ref()
        );
        let transport_size = env.encoded_len();

        if env.group == group::UNSET {
            if matches!(env.body, Some(Body::Encrypted(_))) {
                log::warn!(
                    "Dropping encrypted envelope with unset group uid={}",
                    env.uid
                );
                return Ok(ControllerResult::unchanged());
            }
        } else {
            let profile = self.profile.read();
            let Some(receive_group) = profile.groups.receive_group(env.group) else {
                log::debug!(
                    "receive_network dropped uid={} unknown or disabled group={}",
                    env.uid,
                    env.group
                );
                return Ok(ControllerResult::unchanged());
            };
            if !matches!(env.body, Some(Body::Encrypted(_))) {
                log::warn!(
                    "Dropping plaintext network envelope uid={} group={}",
                    env.uid,
                    env.group
                );
                return Ok(ControllerResult::unchanged());
            }
            let passphrase = receive_group.passphrase.clone();
            drop(profile);
            match decrypt_group_envelope(&env, &passphrase) {
                Ok(decrypted) => env = decrypted,
                Err(error) => {
                    log::warn!(
                        "Dropping envelope uid={} group={} after decryption failure: {}",
                        env.uid,
                        env.group,
                        error
                    );
                    return Ok(ControllerResult::unchanged());
                }
            }
        }

        let env_clone = env.clone();
        let cmd = match env.body {
            Some(Body::Command(cmd)) => cmd,

            _ => {
                return Err(EnvelopeError::InvalidBody.into());
            }
        };

        match cmd.cmd {
            Some(Cmd::AddFeature(add)) => {
                let feature = add.feature.ok_or(EnvelopeError::MissingFeature)?;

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
                    &env_clone,
                    &self.profile,
                    transport_size,
                );
                let result = self.receive_feature(map, feature, false)?;
                self.map_state.read().object_info.write().upsert(info);
                Ok(result)
            }

            Some(Cmd::UpdateFeature(update)) => {
                let feature = update.feature.ok_or(EnvelopeError::MissingFeature)?;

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
                    &env_clone,
                    &self.profile,
                    transport_size,
                );
                let result = self.receive_feature(map, feature, false)?;
                self.map_state.read().object_info.write().upsert(info);
                Ok(result)
            }

            Some(Cmd::RemoveFeature(rem)) => {
                let result = self.remove_feature(map, rem.uid.clone(), false)?;
                self.map_state.read().object_info.write().remove(&rem.uid);
                Ok(result)
            }

            Some(Cmd::UpdatePli(update)) => {
                let location = update.location.ok_or(EnvelopeError::InvalidCommand)?;
                let pos = location
                    .pos
                    .as_ref()
                    .ok_or(EnvelopeError::MissingPosition)?;

                let now = crate::time::now_ts().seconds.max(0) as u64;
                if PliFreshness::at(location.ts, now) == PliFreshness::Expired {
                    log::debug!(
                        "Ignoring expired PLI uid={} age={}s",
                        location.uid,
                        now.saturating_sub(location.ts)
                    );
                    return Ok(ControllerResult::unchanged());
                }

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
                let info = MapObjectInfo::pli(
                    location,
                    envelope_timestamp(&env_clone),
                    env_clone.sender_uid.clone(),
                    vec![env_clone.group],
                    env_clone.sender_uid == own_uid,
                    transport_size,
                );
                self.map_state.read().object_info.write().upsert(info);

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: render.map_changed,
                })
            }

            Some(Cmd::SendChatMessage(cmd)) => {
                let message = cmd.message.ok_or(EnvelopeError::InvalidCommand)?;

                self.receive_chat(map, message, &env_clone)
            }

            Some(Cmd::SendPicture(_)) => {
                // Picture transport is not rendered yet. Historical replay can legitimately
                // contain these messages, so ignoring one must not terminate the runtime thread.
                log::warn!(
                    "Ignoring unsupported SendPicture message uid={}",
                    env_clone.uid
                );
                Ok(ControllerResult::unchanged())
            }

            Some(Cmd::UpdateStream(cmd)) => {
                let stream = cmd.stream.ok_or(EnvelopeError::InvalidCommand)?;

                self.receive_camera(map, CameraEvent::StreamAnnounce(stream))
            }

            Some(Cmd::PublishWebrtcSignal(cmd)) => {
                let signal = cmd.signal.ok_or(EnvelopeError::InvalidCommand)?;

                self.receive_camera(map, CameraEvent::WebRtcSignal(signal))
            }

            _ => {
                log::error!("Unknown command: {:?}", cmd.cmd);
                Err(EnvelopeError::InvalidCommand.into())
            }
        }
    }
}

fn network_feature_info(
    feature: crate::felrax_message::Feature,
    env: &Envelope,
    profile: &crate::profile::ProfileHandle,
    transport_size: usize,
) -> MapObjectInfo {
    let own_uid = profile.read().identity.uid.clone();
    MapObjectInfo::feature(
        feature,
        envelope_timestamp(env),
        env.sender_uid.clone(),
        vec![env.group],
        env.sender_uid == own_uid,
        transport_size,
    )
}

fn envelope_timestamp(env: &Envelope) -> u64 {
    env.ts
        .as_ref()
        .map(|timestamp| timestamp.seconds.max(0) as u64)
        .unwrap_or_default()
}
