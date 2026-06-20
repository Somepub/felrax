use galileo::Map as GalileoMap;
use log::debug;

use crate::{
    felrax_message::{
        ChatMessage as ChatMessageProto, Envelope, Feature as FeatureProto, RemoveFeature,
        StreamAnnounce, WebRtcSignal, command::Cmd, envelope::Body::Command, feature::Geom,
    },
    group,
    map::{
        chat::ChatMessage,
        controller::{ControllerResult, MapController, events::CameraEvent},
        pli::PliLocationUpdate,
        renderer::{FeatureSource, RenderEvent, RenderReceiver as _, RenderResult},
    },
    plugin::PluginError,
    util::time::now_ts,
};

pub trait PluginReceiver {
    fn receive_plugin(
        &mut self,
        map: &mut GalileoMap,
        env: Envelope,
    ) -> Result<ControllerResult, PluginError>;

    fn process_add_feature(
        &mut self,
        map: &mut GalileoMap,
        feature: FeatureProto,
        env: &Envelope,
    ) -> Result<ControllerResult, PluginError>;

    fn process_remove_feature(
        &mut self,
        map: &mut GalileoMap,
        msg: RemoveFeature,
    ) -> Result<ControllerResult, PluginError>;

    fn process_chat_message(
        &mut self,
        map: &mut GalileoMap,
        msg: ChatMessageProto,
        env: &Envelope,
    ) -> Result<ControllerResult, PluginError>;

    fn process_stream_announce(
        &mut self,
        sa: StreamAnnounce,
        env: &Envelope,
    ) -> Result<ControllerResult, PluginError>;

    fn process_webrtc_signal(&mut self, sig: WebRtcSignal)
    -> Result<ControllerResult, PluginError>;
}

impl PluginReceiver for MapController {
    fn receive_plugin(
        &mut self,
        map: &mut GalileoMap,
        env: Envelope,
    ) -> Result<ControllerResult, PluginError> {
        let env_clone = env.clone();

        if env.group != group::UNSET {
            let receives = self
                .device
                .groups
                .values()
                .any(|group| group.enabled && group.receive && group.id == env.group);

            if !receives {
                return Ok(ControllerResult::unchanged());
            }
        }

        let Some(Command(cmd_body)) = env.body else {
            return Err(PluginError::InvalidPluginBody);
        };

        match cmd_body.cmd {
            Some(Cmd::AddFeature(add)) => {
                let feature = add.feature.ok_or(PluginError::MissingFeature)?;

                self.process_add_feature(map, feature, &env_clone)
            }

            Some(Cmd::RemoveFeature(rem)) => self.process_remove_feature(map, rem),

            Some(Cmd::ChatMessage(msg)) => self.process_chat_message(map, msg, &env_clone),

            Some(Cmd::StreamAnnounce(sa)) => self.process_stream_announce(sa, &env_clone),

            Some(Cmd::WebrtcSignal(sig)) => self.process_webrtc_signal(sig),

            _ => Err(PluginError::InvalidPluginCommand),
        }
    }

    fn process_add_feature(
        &mut self,
        map: &mut GalileoMap,
        feature: FeatureProto,
        env: &Envelope,
    ) -> Result<ControllerResult, PluginError> {
        match feature.geom.clone().ok_or(PluginError::MissingGeom)? {
            Geom::Pli(pli) => {
                if self.device.uid == env.sender_uid {
                    return Ok(ControllerResult::unchanged());
                }

                let pos = feature.pos.ok_or(PluginError::MissingPos)?;

                let result = self.renderer.render(
                    map,
                    &self.overlay_state,
                    RenderEvent::PliLocation(PliLocationUpdate {
                        uid: feature.uid,
                        callsign: pli.callsign,
                        lat: pos.lat,
                        lon: pos.lon,
                        ts: pli.ts,
                    }),
                )?;

                Ok(controller_from_render(result))
            }

            _ => {
                let result = self.renderer.render(
                    map,
                    &self.overlay_state,
                    RenderEvent::AddFeature {
                        feature,
                        source: FeatureSource::Remote,
                    },
                )?;

                Ok(controller_from_render(result))
            }
        }
    }

    fn process_remove_feature(
        &mut self,
        map: &mut GalileoMap,
        msg: RemoveFeature,
    ) -> Result<ControllerResult, PluginError> {
        let result = self.renderer.render(
            map,
            &self.overlay_state,
            RenderEvent::RemoveFeature { uid: msg.uid },
        )?;

        Ok(controller_from_render(result))
    }

    fn process_chat_message(
        &mut self,
        map: &mut GalileoMap,
        msg: ChatMessageProto,
        env: &Envelope,
    ) -> Result<ControllerResult, PluginError> {
        debug!("Received chat message: {:?}", msg);

        if msg.recipient_uid != self.device.uid {
            return Ok(ControllerResult::unchanged());
        }

        let ts = msg
            .ts
            .as_ref()
            .map(|t| t.seconds as u64)
            .unwrap_or_else(|| now_ts().seconds as u64);

        let chat = {
            let overlay = self.overlay_state.read();
            overlay.chat.clone()
        };

        let pushed = chat.write().push_message(
            env.sender_uid.clone(),
            ChatMessage {
                uid: msg.uid.clone(),
                text: msg.message,
                ts,
                from_self: false,
            },
        );

        if !pushed {
            return Ok(ControllerResult::unchanged());
        }

        let result = self.renderer.render(
            map,
            &self.overlay_state,
            RenderEvent::SetPliUnread {
                uid: env.sender_uid.clone(),
                unread: true,
            },
        )?;

        Ok(ControllerResult {
            map_changed: result.map_changed,
            ui_changed: true,
        })
    }

    fn process_stream_announce(
        &mut self,
        sa: StreamAnnounce,
        env: &Envelope,
    ) -> Result<ControllerResult, PluginError> {
        if let Some(ts) = &env.ts {
            let age = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64
                - ts.seconds;

            if age > 120 {
                log::debug!(
                    "Ignoring stale StreamAnnounce from {} age={}s",
                    env.sender_uid,
                    age,
                );

                return Ok(ControllerResult::unchanged());
            }
        }

        self.overlay_state
            .write()
            .camera_events
            .push_back(CameraEvent::StreamAnnounce(sa));

        Ok(ControllerResult::ui_changed())
    }

    fn process_webrtc_signal(
        &mut self,
        sig: WebRtcSignal,
    ) -> Result<ControllerResult, PluginError> {
        if !sig.to_uid.is_empty() && sig.to_uid != self.device.uid {
            return Ok(ControllerResult::unchanged());
        }

        if sig.from_uid == self.device.uid {
            return Ok(ControllerResult::unchanged());
        }

        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0);

        if sig.ts_ms > 0 && now_ms - sig.ts_ms > 60_000 {
            log::debug!(
                "Ignoring stale WebRtcSignal from {} age={}ms",
                sig.from_uid,
                now_ms - sig.ts_ms,
            );

            return Ok(ControllerResult::unchanged());
        }

        self.overlay_state
            .write()
            .camera_events
            .push_back(CameraEvent::WebRtcSignal(sig));

        Ok(ControllerResult::ui_changed())
    }
}

fn controller_from_render(result: RenderResult) -> ControllerResult {
    ControllerResult {
        map_changed: result.map_changed,
        ui_changed: result.map_changed,
    }
}
