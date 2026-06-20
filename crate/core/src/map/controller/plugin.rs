use galileo::Map;
use log::debug;

use crate::{
    felrax_message::{
        ChatMessage as ChatMessageProto, Envelope, Feature as FeatureProto, RemoveFeature,
        StreamAnnounce, WebRtcSignal, command::Cmd, envelope::Body::Command, feature::Geom,
    },
    group,
    map::{
        LayerType, MapState, ShapeFeature,
        chat::ChatMessage,
        controller::{ControllerEvent, MapController},
    },
    plugin::PluginError,
    util::time::now_ts,
};

pub trait PluginReceiver {
    fn receive_plugin(&mut self, map: &mut Map, env: Envelope) -> Result<(), PluginError>;
    fn process_add_feature(
        &mut self,
        map: &mut Map,
        feature: &FeatureProto,
        env: &Envelope,
    ) -> Result<(), PluginError>;
    fn process_remove_feature(&mut self, feature: &RemoveFeature) -> Result<(), PluginError>;
    fn process_chat_message(
        &mut self,
        msg: &ChatMessageProto,
        env: &Envelope,
    ) -> Result<(), PluginError>;
    fn process_stream_announce(
        &mut self,
        sa: &StreamAnnounce,
        env: &Envelope,
    ) -> Result<(), PluginError>;
    fn process_webrtc_signal(&mut self, sig: &WebRtcSignal) -> Result<(), PluginError>;
}

impl PluginReceiver for MapController {
    fn receive_plugin(&mut self, map: &mut Map, env: Envelope) -> Result<(), PluginError> {
        let env_clone: Envelope = env.clone();
        if env.group != group::UNSET {
            let receives = self
                .device
                .groups
                .values()
                .any(|g| g.enabled && g.receive && g.id == env.group);
            if !receives {
                return Ok(());
            }
        }

        match env.body {
            Some(Command(cmd_body)) => match cmd_body.cmd {
                Some(Cmd::AddFeature(add)) => {
                    self.process_add_feature(
                        map,
                        &add.feature.ok_or(PluginError::MissingFeature)?,
                        &env_clone,
                    )?;
                }

                Some(Cmd::RemoveFeature(rem)) => {
                    self.process_remove_feature(&rem)?;
                }

                Some(Cmd::ChatMessage(msg)) => {
                    self.process_chat_message(&msg, &env_clone)?;
                }

                Some(Cmd::StreamAnnounce(sa)) => {
                    self.process_stream_announce(&sa, &env_clone)?;
                }

                Some(Cmd::WebrtcSignal(sig)) => {
                    self.process_webrtc_signal(&sig)?;
                }

                _ => {
                    return Err(PluginError::InvalidPluginCommand);
                }
            },

            _ => {
                return Err(PluginError::InvalidPluginBody);
            }
        }

        Ok(())
    }

    fn process_add_feature(
        &mut self,
        map: &mut Map,
        feature_msg: &FeatureProto,
        env: &Envelope,
    ) -> Result<(), PluginError> {
        debug!(
            "Adding feature: {} {:?}",
            feature_msg.uid,
            feature_msg.geom.as_ref()
        );

        match feature_msg.geom.clone().ok_or(PluginError::MissingGeom)? {
            Geom::Pli(pli) => {
                let pos = feature_msg.pos.ok_or(PluginError::MissingPos)?;
                if self.device.uid != env.sender_uid {
                    self.overlay_state.write().pli.write().update_from_proto(
                        feature_msg.uid.clone(),
                        pli.callsign.clone(),
                        pos.lat,
                        pos.lon,
                        pli.ts,
                    );
                }
            }

            _ => {
                let shape = ShapeFeature::try_from((feature_msg.clone(), &*map))?;
                let kind = get_geo_kind(&feature_msg)?;
                let id = MapState::add_shape(&self.layer_manager, map, kind, shape);
                log::debug!("add feature: uid={} id={:?}", feature_msg.uid, id);
            }
        }

        Ok(())
    }

    fn process_remove_feature(&mut self, msg: &RemoveFeature) -> Result<(), PluginError> {
        //Map::remove_shape(layer_manager, map, kind, rem.uid);
        Ok(())
    }

    fn process_chat_message(
        &mut self,
        msg: &ChatMessageProto,
        env: &Envelope,
    ) -> Result<(), PluginError> {
        debug!("Received chat message: {:?}", msg);
        if msg.recipient_uid != self.device.uid {
            return Ok(());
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

        if pushed {
            self.overlay_state
                .read()
                .pli
                .write()
                .set_unread(&env.sender_uid, true);
        }

        Ok(())
    }

    fn process_stream_announce(
        &mut self,
        sa: &StreamAnnounce,
        env: &Envelope,
    ) -> Result<(), PluginError> {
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
                return Ok(());
            }
        }
        /*self.overlay_state
        .write()
        .active_streams
        .insert(sa.stream_uid.clone(), sa);*/

        Ok(())
    }

    fn process_webrtc_signal(&mut self, signal: &WebRtcSignal) -> Result<(), PluginError> {
        if !signal.to_uid.is_empty() && signal.to_uid != self.device.uid {
            return Ok(());
        }

        if signal.from_uid == self.device.uid {
            return Ok(());
        }

        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);

        if signal.ts_ms > 0 && now_ms - signal.ts_ms > 60_000 {
            return Ok(());
        }

        /*self.overlay_state
        .write()
        .events
        .push_back(ControllerEvent::WebRtc(signal));*/

        Ok(())
    }
}

fn get_geo_kind(f: &FeatureProto) -> Result<LayerType, PluginError> {
    match f.geom.as_ref() {
        Some(Geom::Dot(_)) => Ok(LayerType::Marker),
        Some(Geom::Milsymbol(_)) => Ok(LayerType::Marker),
        Some(Geom::Rectangle(_)) => Ok(LayerType::Draw),
        Some(Geom::Circle(_)) => Ok(LayerType::Draw),
        Some(Geom::Text(_)) => Ok(LayerType::Draw),
        None => Err(PluginError::MissingGeom),
        Some(_) => todo!("unsupported geom type"),
    }
}
