use galileo::Map as GalileoMap;

use crate::{
    device::Device,
    felrax_message::Envelope,
    map::{OverlayHandle, layer::LayerManager},
};

struct MapReceiver {
    layer_manager: LayerManager,
    map: &mut GalileoMap,
    overlay_state: OverlayHandle,
    device: Device,
}

impl MapReceiver {
    pub fn new(
        layer_manager: &LayerManager,
        map: &mut GalileoMap,
        overlay_state: &OverlayHandle,
        device: &Device,
    ) -> Self {
        Self {
            layer_manager: layer_manager.clone(),
            map,
            overlay_state: overlay_state.clone(),
            device: device.clone(),
        }
    }

    pub fn apply_plugin_command(env: Envelope) -> Result<(), PluginError> {
        if env.group != group::UNSET {
            let receives = device
                .groups
                .values()
                .any(|g| g.enabled && g.receive && g.id == env.group);
            if !receives {
                return Ok(());
            }
        }

        match env.body {
            Some(Body::Command(cmd_body)) => match cmd_body.cmd {
                Some(command::Cmd::AddFeature(add)) => {
                    let feature_msg = add.feature.ok_or(PluginError::MissingFeature)?;

                    debug!(
                        "Adding feature: {} {:?}",
                        feature_msg.uid,
                        feature_msg.geom.as_ref()
                    );

                    match feature_msg.geom.clone().ok_or(PluginError::MissingGeom)? {
                        proto_feature::Geom::Pli(pli) => {
                            let pos = feature_msg.pos.ok_or(PluginError::MissingPos)?;
                            if device.uid != env.sender_uid {
                                overlay_state.write().pli.write().update_from_proto(
                                    feature_msg.uid.clone(),
                                    pli.callsign.clone(),
                                    pos.lat,
                                    pos.lon,
                                    pli.ts,
                                );
                            }
                        }

                        _ => {
                            /*if deleted_uids.contains(&feature_msg.uid) {
                                log::debug!("skip deleted: uid={}", feature_msg.uid);
                                return Ok(());
                            }*/
                            log::debug!("add feature: uid={}", feature_msg.uid);
                            let shape = ShapeFeature::try_from((feature_msg.clone(), &*map))?;
                            let kind = get_geo_kind(&feature_msg)?;
                            let id = Map::add_shape(layer_manager, map, kind, shape);
                        }
                    }
                }

                Some(command::Cmd::RemoveFeature(rem)) => {
                    //Map::remove_shape(layer_manager, map, kind, rem.uid);
                }

                Some(command::Cmd::ChatMessage(msg)) => {
                    debug!("Received chat message: {:?}", msg);
                    if msg.recipient_uid != device.uid {
                        return Ok(());
                    }

                    let ts = msg
                        .ts
                        .as_ref()
                        .map(|t| t.seconds as u64)
                        .unwrap_or_else(|| {
                            SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs()
                        });

                    let pushed = overlay_state.read().chat.write().push_message(
                        env.sender_uid.clone(),
                        chat::ChatMessage {
                            uid: msg.uid.clone(),
                            text: msg.message,
                            ts,
                            from_self: false,
                        },
                    );

                    if pushed {
                        overlay_state
                            .read()
                            .pli
                            .write()
                            .set_unread(&env.sender_uid, true);
                    }
                }

                Some(command::Cmd::StreamAnnounce(sa)) => {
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
                    overlay_state
                        .write()
                        .active_streams
                        .insert(sa.stream_uid.clone(), sa);
                }

                Some(command::Cmd::WebrtcSignal(sig)) => {
                    if !sig.to_uid.is_empty() && sig.to_uid != device.uid {
                        return Ok(());
                    }

                    if sig.from_uid == device.uid {
                        return Ok(());
                    }
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    if sig.ts_ms > 0 && now_ms - sig.ts_ms > 60_000 {
                        log::debug!(
                            "Ignoring stale WebRtcSignal from {} (age={}ms)",
                            sig.from_uid,
                            now_ms - sig.ts_ms
                        );
                        return Ok(());
                    }

                    overlay_state.write().pending_iroh_signals.push(sig);
                }

                _ => {}
            },

            _ => return Err(PluginError::InvalidPluginBody),
        }

        Ok(())
    }
}
