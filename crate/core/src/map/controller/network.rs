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
        let env_clone = env.clone();
        if env.group != group::UNSET {
            let profile = self.profile.read();
            let receives = profile
                .groups
                .active_receive_groups()
                .iter()
                .any(|g| *g == env.group);

            if !receives {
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

                self.receive_feature(map, feature, false)
            }

            Some(Cmd::RemoveFeature(rem)) => self.remove_feature(map, rem.uid, false),

            Some(Cmd::ChatMessage(msg)) => self.receive_chat(map, msg, &env_clone),

            Some(Cmd::StreamAnnounce(sa)) => {
                self.receive_camera(map, CameraEvent::StreamAnnounce(sa))
            }

            Some(Cmd::WebrtcSignal(sig)) => {
                self.receive_camera(map, CameraEvent::WebRtcSignal(sig))
            }

            _ => Err(EnvelopeError::InvalidCommand.into()),
        }
    }
}
