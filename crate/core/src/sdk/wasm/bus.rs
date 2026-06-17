use std::collections::HashSet;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::RwLock;
use prost::Message;
use wasm_bindgen::prelude::*;

use crate::device::Device;
use crate::group;
use crate::map::chat::{ChatHandle, ChatMessage};
use crate::map::feature_index::PluginFeatureIndex;
use crate::map::pli::PliHandle;
use crate::map::self_marker::SelfMarkerRef;

#[wasm_bindgen]
pub struct WasmBus {
    device: Arc<RwLock<Device>>,
    self_marker: SelfMarkerRef,
    pli: PliHandle,
    chat: ChatHandle,
    feature_index: Arc<RwLock<PluginFeatureIndex>>,
    deleted_uids: Arc<RwLock<HashSet<String>>>,
    active_streams: Arc<RwLock<std::collections::HashMap<String, JsValue>>>,
    pending_signals: Arc<RwLock<Vec<JsValue>>>,
    outgoing: Arc<RwLock<Option<js_sys::Function>>>,
    redraw: Arc<RwLock<Option<js_sys::Function>>>,
}

#[wasm_bindgen]
impl WasmBus {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self {
            device: Arc::new(RwLock::new(Device::generate_default())),
            self_marker: Arc::new(RwLock::new(crate::map::self_marker::SelfMarker::new())),
            pli: Arc::new(RwLock::new(crate::map::pli::Pli::new())),
            chat: Arc::new(RwLock::new(crate::map::chat::ChatState::default())),
            feature_index: Arc::new(RwLock::new(PluginFeatureIndex::default())),
            deleted_uids: Arc::new(RwLock::new(HashSet::new())),
            active_streams: Arc::new(RwLock::new(std::collections::HashMap::new())),
            pending_signals: Arc::new(RwLock::new(Vec::new())),
            outgoing: Arc::new(RwLock::new(None)),
            redraw: Arc::new(RwLock::new(None)),
        }
    }

    pub fn set_device(&self, json: &str) -> Result<(), JsValue> {
        let device: Device =
            serde_json::from_str(json).map_err(|e| JsValue::from_str(&format!("{}", e)))?;
        *self.device.write() = device;
        Ok(())
    }

    pub fn get_device_json(&self) -> String {
        serde_json::to_string(&*self.device.read()).unwrap_or_default()
    }

    pub fn on_outgoing(&self, cb: js_sys::Function) {
        *self.outgoing.write() = Some(cb);
    }

    pub fn on_redraw(&self, cb: js_sys::Function) {
        *self.redraw.write() = Some(cb);
    }

    pub fn push_envelope(&self, bytes: Vec<u8>) {
        self.process_envelope(bytes);
    }

    pub fn poll(&self) {
        let mut changed = false;

        if self.pli.write().tick() {
            changed = true;
        }

        if changed {
            self.request_redraw();
        }
    }

    pub fn update_gps(&self, lat: f64, lon: f64, heading: f64) {
        self.self_marker
            .write()
            .update_my_position(lat, lon, heading);
        let mut gps = self.device.write();
        gps.location_enabled = true;
        self.request_redraw();
    }

    fn process_envelope(&self, bytes: Vec<u8>) {
        let env = match crate::felrax_message::Envelope::decode(bytes.as_slice()) {
            Ok(v) => v,
            Err(e) => {
                log::error!("Failed to decode envelope: {}", e);
                return;
            }
        };

        let device = self.device.read();
        if env.group != group::UNSET
            && !device
                .groups
                .values()
                .any(|g| g.enabled && g.receive && g.id == env.group)
        {
            return;
        }
        drop(device);

        use crate::felrax_message::envelope::Body;
        use crate::felrax_message::{command, feature as proto_feature};

        match env.body {
            Some(Body::Command(cmd)) => match cmd.cmd {
                Some(command::Cmd::AddFeature(add)) => {
                    if let Some(feature) = add.feature {
                        if let Some(geom) = feature.geom {
                            match geom {
                                proto_feature::Geom::Pli(pli) => {
                                    if let Some(pos) = feature.pos {
                                        let dev = self.device.read();
                                        if dev.uid != env.sender_uid {
                                            self.pli.write().update_pli(
                                                feature.uid,
                                                pli.callsign,
                                                pos.lat,
                                                pos.lon,
                                                pli.ts,
                                            );
                                            self.request_redraw();
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }

                Some(command::Cmd::RemoveFeature(rem)) => {
                    let uid = rem.uid;
                    self.pli.write().remove_pli(&uid);
                    self.feature_index.write().remove_by_uid(&uid);
                    self.deleted_uids.write().insert(uid);
                    self.request_redraw();
                }

                Some(command::Cmd::ChatMessage(msg)) => {
                    let dev = self.device.read();
                    if msg.recipient_uid != dev.uid {
                        return;
                    }
                    drop(dev);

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

                    let pushed = self.chat.write().push_message(
                        env.sender_uid.clone(),
                        ChatMessage {
                            uid: msg.uid,
                            text: msg.message,
                            ts,
                            from_self: false,
                        },
                    );

                    if pushed {
                        self.pli.write().set_unread(&env.sender_uid, true);
                        self.request_redraw();
                    }
                }

                Some(command::Cmd::StreamAnnounce(sa)) => {
                    if let Some(ts) = &env.ts {
                        let age = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap()
                            .as_secs() as i64
                            - ts.seconds;
                        if age > 120 {
                            return;
                        }
                    }
                    self.active_streams
                        .write()
                        .insert(sa.stream_uid.clone(), JsValue::NULL);
                }

                Some(command::Cmd::WebrtcSignal(sig)) => {
                    if !sig.to_uid.is_empty() && sig.to_uid != self.device.read().uid {
                        return;
                    }
                    if sig.from_uid == self.device.read().uid {
                        return;
                    }
                    let now_ms = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    if sig.ts_ms > 0 && now_ms - sig.ts_ms > 60_000 {
                        return;
                    }
                    self.pending_signals.write().push(JsValue::NULL);
                }

                _ => {}
            },
            _ => {}
        }
    }

    pub fn send_command(&self, bytes: Vec<u8>) {
        if let Some(ref cb) = *self.outgoing.read() {
            let array = js_sys::Uint8Array::new_with_length(bytes.len() as u32);
            array.copy_from(&bytes);
            let _ = cb.call1(&JsValue::NULL, &array);
        }
    }

    fn request_redraw(&self) {
        if let Some(ref cb) = *self.redraw.read() {
            let _ = cb.call0(&JsValue::NULL);
        }
    }
}
