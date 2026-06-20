use galileo::Map;
use log::debug;

use crate::{
    felrax_message::{
        ChatMessage as ChatMessageProto, Envelope, Feature as FeatureProto, RemoveFeature,
        StreamAnnounce, WebRtcSignal, command::Cmd, envelope::Body::Command, feature::Geom,
    },
    group,
    map::{
        chat::ChatMessage,
        controller::{ControllerResult, MapController},
        renderer::{
            FeatureSource, PliLocationUpdate, RenderEvent, RenderReceiver as _, RenderResult,
        },
    },
    plugin::PluginError,
    util::time::now_ts,
};

pub trait PluginReceiver {
    fn receive_plugin(&mut self, map: &mut Map, env: Envelope)
    -> Result<RenderResult, PluginError>;
    fn process_add_feature(
        &mut self,
        map: &mut Map,
        feature: &FeatureProto,
        env: &Envelope,
    ) -> Result<ControllerResult, PluginError>;
    fn process_remove_feature(&mut self, msg: &RemoveFeature) -> Result<RenderResult, PluginError>;
    fn process_chat_message(
        &mut self,
        map: &mut Map,
        msg: &ChatMessageProto,
        env: &Envelope,
    ) -> Result<RenderResult, PluginError>;
    fn process_stream_announce(
        &mut self,
        sa: &StreamAnnounce,
        env: &Envelope,
    ) -> Result<RenderResult, PluginError>;
    fn process_webrtc_signal(&mut self, sig: &WebRtcSignal) -> Result<RenderResult, PluginError>;
}

impl PluginReceiver for MapController {
    fn receive_plugin(
        &mut self,
        map: &mut Map,
        env: Envelope,
    ) -> Result<RenderResult, PluginError> {
        let env_clone = env.clone();

        if env.group != group::UNSET {
            let receives = self
                .device
                .groups
                .values()
                .any(|g| g.enabled && g.receive && g.id == env.group);
            if !receives {
                return Ok(RenderResult::unchanged());
            }
        }

        let cmd_body = match env.body {
            Some(Command(cmd)) => cmd,
            _ => return Err(PluginError::InvalidPluginBody),
        };

        match cmd_body.cmd {
            Some(Cmd::AddFeature(add)) => {
                let feature = add.feature.ok_or(PluginError::MissingFeature)?;
                self.process_add_feature(map, &feature, &env_clone)
            }

            Some(Cmd::RemoveFeature(rem)) => self.process_remove_feature(&rem),

            Some(Cmd::ChatMessage(msg)) => self.process_chat_message(map, &msg, &env_clone),

            Some(Cmd::StreamAnnounce(sa)) => self.process_stream_announce(&sa, &env_clone),

            Some(Cmd::WebrtcSignal(sig)) => self.process_webrtc_signal(&sig),

            _ => Err(PluginError::InvalidPluginCommand),
        }
    }

    fn process_add_feature(
        &mut self,
        map: &mut Map,
        feature: &FeatureProto,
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

                Ok(ControllerResult {
                    map_changed: result.map_changed,
                    ui_changed: result.map_changed,
                })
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

                Ok(ControllerResult {
                    map_changed: result.map_changed,
                    ui_changed: result.map_changed,
                })
            }
        }
    }

    fn process_remove_feature(
        &mut self,
        _msg: &RemoveFeature,
    ) -> Result<RenderResult, PluginError> {
        Ok(RenderResult::unchanged())
    }

    fn process_chat_message(
        &mut self,
        map: &mut Map,
        msg: &ChatMessageProto,
        env: &Envelope,
    ) -> Result<RenderResult, PluginError> {
        debug!("Received chat message: {:?}", msg);

        if msg.recipient_uid != self.device.uid {
            return Ok(RenderResult::unchanged());
        }

        let ts = msg
            .ts
            .as_ref()
            .map(|t| t.seconds as u64)
            .unwrap_or_else(|| now_ts().seconds as u64);

        let pushed = self.overlay_state.read().chat.write().push_message(
            env.sender_uid.clone(),
            ChatMessage {
                uid: msg.uid.clone(),
                text: msg.message.clone(),
                ts,
                from_self: false,
            },
        );

        if !pushed {
            return Ok(RenderResult::unchanged());
        }

        self.renderer.render(
            map,
            &self.overlay_state,
            RenderEvent::SetPliUnread {
                uid: env.sender_uid.clone(),
                unread: true,
            },
        )
    }

    fn process_stream_announce(
        &mut self,
        sa: &StreamAnnounce,
        env: &Envelope,
    ) -> Result<RenderResult, PluginError> {
        if let Some(ts) = &env.ts {
            let age = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64
                - ts.seconds;
            if age > 120 {
                log::debug!(
                    "Ignoring stale StreamAnnounce from {} (age={age}s)",
                    env.sender_uid
                );
                return Ok(RenderResult::unchanged());
            }
        }

        self.overlay_state.write().camera_events.push_back(
            crate::map::controller::CameraEvent::StreamAnnounce(sa.clone()),
        );

        Ok(RenderResult::unchanged())
    }

    fn process_webrtc_signal(&mut self, sig: &WebRtcSignal) -> Result<RenderResult, PluginError> {
        if !sig.to_uid.is_empty() && sig.to_uid != self.device.uid {
            return Ok(RenderResult::unchanged());
        }
        if sig.from_uid == self.device.uid {
            return Ok(RenderResult::unchanged());
        }

        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);

        if sig.ts_ms > 0 && now_ms - sig.ts_ms > 60_000 {
            return Ok(RenderResult::unchanged());
        }

        self.overlay_state.write().camera_events.push_back(
            crate::map::controller::CameraEvent::WebRtcSignal(sig.clone()),
        );

        Ok(RenderResult::unchanged())
    }
}
