use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::ahash::HashSet;
use felrax_core::device::Device;
use felrax_core::felrax_message::envelope::Body;
use felrax_core::group;
use felrax_core::map::layer::LayerManager;
use felrax_core::map::{
    LayerType, Map, OverlayHandle, ShapeFeature, ShapeStyle, chat,
    screen_points_to_symbol_diameter_px, screen_px_to_symbol_diameter,
};
use felrax_core::milsymbol::{MilSymbol, MilSymbolOptions};
use felrax_core::plugin::PluginError;
use felrax_core::plugin::bus::PluginBus;
use felrax_core::util::time::now_ts;
use galileo::layer::FeatureId;
use galileo::{Color, Map as GalileoMap};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2, Size, Vector2};
use galileo_types::geometry::Geom;
use galileo_types::impls::{ClosedContour, Polygon};

use felrax_core::felrax_message::{
    ChatMessage, Envelope, Event, Feature, Version, command, envelope, event,
    feature as proto_feature,
};
use log::debug;
use prost_types::Timestamp;
use short_uuid::short;

use crate::components::milsymbol::milsymbol_builder::rasterize_svg;

#[derive(Default)]
pub struct PluginFeatureIndex {
    by_uid: HashMap<String, (LayerType, FeatureId)>,
    by_feature_id: HashMap<FeatureId, String>,
    self_placed: std::collections::HashSet<String>,
}

impl PluginFeatureIndex {
    /// Register a feature received from the network.
    pub fn insert(&mut self, uid: String, kind: LayerType, id: FeatureId) {
        self.by_uid.insert(uid.clone(), (kind, id));
        self.by_feature_id.insert(id, uid);
    }

    /// Register a feature placed by THIS device.
    pub fn insert_self(&mut self, uid: String, kind: LayerType, id: FeatureId) {
        self.self_placed.insert(uid.clone());
        self.insert(uid, kind, id);
    }

    pub fn is_self_placed(&self, uid: &str) -> bool {
        self.self_placed.contains(uid)
    }

    pub fn remove_by_uid(&mut self, uid: &str) -> Option<(LayerType, FeatureId)> {
        if let Some((kind, id)) = self.by_uid.remove(uid) {
            self.by_feature_id.remove(&id);
            self.self_placed.remove(uid);
            Some((kind, id))
        } else {
            None
        }
    }

    /// Remove by local FeatureId (e.g. when the user deletes via the UI).
    /// Returns the network UID so the caller can persist the tombstone.
    pub fn remove_by_feature_id(&mut self, fid: FeatureId) -> Option<String> {
        if let Some(uid) = self.by_feature_id.remove(&fid) {
            self.by_uid.remove(&uid);
            self.self_placed.remove(&uid);
            Some(uid)
        } else {
            None
        }
    }
}

pub fn apply_plugin_command(
    layer_manager: &LayerManager,
    map: &mut GalileoMap,
    index: &mut PluginFeatureIndex,
    overlay_state: &OverlayHandle,
    env: Envelope,
    device: &Device,
    deleted_uids: &HashSet<String>,
) -> Result<(), PluginError> {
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
                        // Skip echo of features this device placed itself.
                        if index.by_uid.contains_key(&feature_msg.uid) {
                            log::debug!("skip echo: uid={}", feature_msg.uid);
                            return Ok(());
                        }
                        // Skip features the user has locally deleted.
                        /*if deleted_uids.contains(&feature_msg.uid) {
                            log::debug!("skip deleted: uid={}", feature_msg.uid);
                            return Ok(());
                        }*/
                        log::debug!("add feature: uid={}", feature_msg.uid);
                        let shape = ShapeFeature::try_from((feature_msg.clone(), &*map))?;
                        let kind = get_geo_kind(&feature_msg)?;
                        let id = Map::add_shape(layer_manager, map, kind, shape);
                        index.insert(feature_msg.uid.clone(), kind, id);
                    }
                }
            }

            Some(command::Cmd::RemoveFeature(rem)) => {
                if let Some((kind, id)) = index.remove_by_uid(&rem.uid) {
                    Map::remove_shape(layer_manager, map, kind, id);
                }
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
                // Ignore stale announcements (replayed from bus history)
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
                // Skip signals not addressed to us (to_uid non-empty and not ours)
                if !sig.to_uid.is_empty() && sig.to_uid != device.uid {
                    return Ok(());
                }
                // Don't echo back our own signals
                if sig.from_uid == device.uid {
                    return Ok(());
                }
                // Ignore stale signals older than 60 seconds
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

                // Queue IROH connection offer for the UI to consume.
                overlay_state.write().pending_iroh_signals.push(sig);
            }

            // VideoFrame is no longer used aEUR" silently drop.
            _ => {}
        },

        _ => return Err(PluginError::InvalidPluginBody),
    }

    Ok(())
}

pub fn publish_chat_message(
    bus: &PluginBus,
    sender_uid: &str,
    recipient_uid: &str,
    text: &str,
    group_id: u32,
) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    let env = Envelope {
        version: Version::Version1 as i32,
        uid: short!().to_string(),
        ts: Some(Timestamp {
            seconds: now.as_secs() as i64,
            nanos: 0,
        }),
        sender_uid: sender_uid.to_string(),
        group: group_id,
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::ChatMessage(ChatMessage {
                uid: short!().to_string(),
                recipient_uid: recipient_uid.to_string(),
                message: text.to_string(),
                ts: Some(Timestamp {
                    seconds: now.as_secs() as i64,
                    nanos: 0,
                }),
            })),
        })),
    };

    bus.publish_event(env);
}

fn get_geo_kind(f: &felrax_core::felrax_message::Feature) -> Result<LayerType, PluginError> {
    match f.geom.as_ref() {
        Some(proto_feature::Geom::Dot(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Milsymbol(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Rectangle(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Circle(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Text(_)) => Ok(LayerType::Draw),
        None => Err(PluginError::MissingGeom),
        Some(_) => todo!("unsupported geom type"),
    }
}

pub fn feature_removed_envelope(sender_uid: &str, feature_uid: &str, group_uid: u32) -> Envelope {
    use felrax_core::felrax_message::FeatureRemoved;

    Envelope {
        version: Version::Version1 as i32,
        uid: short!().to_string(),
        ts: Some(now_ts()),
        sender_uid: sender_uid.to_string(),
        group: group_uid,
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureRemoved(FeatureRemoved {
                uid: feature_uid.to_string(),
            })),
        })),
    }
}
