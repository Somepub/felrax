use crate::{
    envelope::EnvelopeError,
    felrax_message::{Envelope, command::Cmd, envelope::Body::Command},
    group,
    map::{
        MapError,
        controller::{
            CameraEvent, CameraReceiver as _, ChatReceiver as _, ControllerResult,
            FeatureReceiver as _, MapController,
        },
        pli::PliLocationUpdate,
        renderer::{RenderEvent, RenderReceiver},
    },
};
use galileo::Map;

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
        log::debug!(
            "receive_network uid={} group={} body={:?}",
            env.uid,
            env.group,
            env.body.as_ref()
        );

        let env_clone = env.clone();

        if env.group != group::UNSET {
            let profile = self.profile.read();
            let receive_groups = profile.groups.active_receive_groups();
            let receives = receive_groups.iter().any(|g| *g == env.group);

            if !receives {
                log::debug!(
                    "receive_network dropped uid={} group={} active_receive_groups={:?}",
                    env.uid,
                    env.group,
                    receive_groups
                );

                return Ok(ControllerResult::unchanged());
            }
        }

        let cmd = match env.body {
            Some(Command(cmd)) => cmd,

            _ => {
                return Err(EnvelopeError::InvalidBody.into());
            }
        };

        match cmd.cmd {
            Some(Cmd::AddFeature(add)) => {
                let feature = add.feature.ok_or(EnvelopeError::MissingFeature)?;

                log::debug!(
                    "receive_network AddFeature uid={} geom={:?}",
                    feature.uid,
                    feature.geom.as_ref()
                );

                self.receive_feature(map, feature, false)
            }

            Some(Cmd::UpdateFeature(update)) => {
                let feature = update.feature.ok_or(EnvelopeError::MissingFeature)?;

                log::debug!(
                    "receive_network UpdateFeature uid={} geom={:?}",
                    feature.uid,
                    feature.geom.as_ref()
                );

                self.receive_feature(map, feature, false)
            }

            Some(Cmd::RemoveFeature(rem)) => self.remove_feature(map, rem.uid, false),

            Some(Cmd::UpdatePli(update)) => {
                let location = update.location.ok_or(EnvelopeError::InvalidCommand)?;
                let pos = location.pos.ok_or(EnvelopeError::MissingPosition)?;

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
                        uid: location.uid,
                        callsign: location.callsign,
                        lat: pos.lat,
                        lon: pos.lon,
                        ts: location.ts,
                    }),
                )?;

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: render.map_changed,
                })
            }

            Some(Cmd::SendChatMessage(cmd)) => {
                let message = cmd.message.ok_or(EnvelopeError::InvalidCommand)?;

                self.receive_chat(map, message, &env_clone)
            }

            Some(Cmd::SendPicture(_)) => todo!(),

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
