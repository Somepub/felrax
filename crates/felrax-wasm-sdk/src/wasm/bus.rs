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
use crate::map::layer::LayerManager;
use crate::map::pli::PliHandle;
use crate::map::pli_symbol::SimplePliSymbol;
use crate::map::self_marker::{SelfMarker, SelfMarkerRef};

#[wasm_bindgen]
pub struct WasmBus {
    device: Arc<RwLock<Device>>,
    marker: Arc<RwLock<Option<SelfMarkerRef>>>,
    pli: Arc<RwLock<Option<PliHandle>>>,
    chat: ChatHandle,
    feature_index: Arc<RwLock<PluginFeatureIndex>>,
    deleted_uids: Arc<RwLock<HashSet<String>>>,
    active_streams: Arc<RwLock<std::collections::HashMap<String, JsValue>>>,
    pending_signals: Arc<RwLock<Vec<JsValue>>>,
    outgoing: Arc<RwLock<Option<js_sys::Function>>>,
    redraw: Arc<RwLock<Option<js_sys::Function>>>,
    egui_ctx: Arc<RwLock<Option<egui::Context>>>,
    map_requires_redraw: Arc<std::sync::atomic::AtomicBool>,
}

#[wasm_bindgen]
impl WasmBus {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        console_error_panic_hook::set_once();
        Self {
            device: Arc::new(RwLock::new(Device::generate_default())),
            marker: Arc::new(RwLock::new(Some(SelfMarkerRef::new(
                parking_lot::RwLock::new(SelfMarker::new()),
            )))),
            pli: Arc::new(RwLock::new(None)),
            chat: Arc::new(RwLock::new(crate::map::chat::ChatState::default())),
            feature_index: Arc::new(RwLock::new(PluginFeatureIndex::default())),
            deleted_uids: Arc::new(RwLock::new(HashSet::new())),
            active_streams: Arc::new(RwLock::new(std::collections::HashMap::new())),
            pending_signals: Arc::new(RwLock::new(Vec::new())),
            outgoing: Arc::new(RwLock::new(None)),
            redraw: Arc::new(RwLock::new(None)),
            egui_ctx: Arc::new(RwLock::new(None)),
            map_requires_redraw: Arc::new(std::sync::atomic::AtomicBool::new(false)),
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
        if let Some(ref pli) = *self.pli.read() {
            if pli.write().tick() {
                self.request_redraw();
            }
        }
    }

    pub fn update_gps(&self, lat: f64, lon: f64, heading: f64) {
        web_sys::console::log_1(&format!("update_gps: {lat},{lon},{heading}").into());
        if let Some(ref m) = *self.marker.read() {
            let mut marker = m.write();
            marker.update_my_position(lat, lon, heading);
            marker.invalidate();
        }
        self.request_redraw();
    }

    pub(crate) fn attach_to_map(
        &self,
        map: &mut galileo::Map,
        manager: &LayerManager<SimplePliSymbol>,
    ) {
        let ppp = map.view().dpi_scale_factor();
        if let Some(ref m) = *self.marker.read() {
            m.write().init_layer(map, manager, 9.0 * ppp);
        }
    }

    fn process_envelope(&self, bytes: Vec<u8>) {
        let env = match crate::felrax_message::Envelope::decode(bytes.as_slice()) {
            Ok(v) => v,
            Err(_) => return,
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

        use crate::felrax_message::command;
        use crate::felrax_message::envelope::Body;
        use crate::felrax_message::feature as pf;

        match env.body {
            Some(Body::Command(cmd)) => match cmd.cmd {
                Some(command::Cmd::AddFeature(add)) => {
                    if let Some(feature) = add.feature {
                        if let Some(pf::Geom::Pli(pli)) = feature.geom {
                            if let Some(pos) = feature.pos {
                                let dev = self.device.read();
                                if dev.uid != env.sender_uid {
                                    if let Some(ref pli_h) = *self.pli.read() {
                                        pli_h.write().update_pli(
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
                        }
                    }
                }
                Some(command::Cmd::RemoveFeature(rem)) => {
                    if let Some(ref pli_h) = *self.pli.read() {
                        pli_h.write().remove_pli(&rem.uid);
                    }
                    self.feature_index.write().remove_by_uid(&rem.uid);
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
                    if self.chat.write().push_message(
                        env.sender_uid.clone(),
                        ChatMessage {
                            uid: msg.uid,
                            text: msg.message,
                            ts,
                            from_self: false,
                        },
                    ) {
                        if let Some(ref pli_h) = *self.pli.read() {
                            pli_h.write().set_unread(&env.sender_uid, true);
                        }
                        self.request_redraw();
                    }
                }
                Some(command::Cmd::StreamAnnounce(sa)) => {
                    if let Some(ts) = &env.ts {
                        if SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap()
                            .as_secs() as i64
                            - ts.seconds
                            > 120
                        {
                            return;
                        }
                    }
                    self.active_streams
                        .write()
                        .insert(sa.stream_uid, JsValue::NULL);
                }
                Some(command::Cmd::WebrtcSignal(sig)) => {
                    if !sig.to_uid.is_empty() && sig.to_uid != self.device.read().uid {
                        return;
                    }
                    if sig.from_uid == self.device.read().uid {
                        return;
                    }
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    if sig.ts_ms > 0 && now - sig.ts_ms > 60_000 {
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
            let arr = js_sys::Uint8Array::new_with_length(bytes.len() as u32);
            arr.copy_from(&bytes);
            let _ = cb.call1(&JsValue::NULL, &arr);
        }
    }

    fn request_redraw(&self) {
        if let Some(ref cb) = *self.redraw.read() {
            let _ = cb.call0(&JsValue::NULL);
        }
        self.map_requires_redraw
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(ref ctx) = *self.egui_ctx.read() {
            ctx.request_repaint();
        }
    }
}

impl WasmBus {
    pub fn set_egui_context(&self, ctx: egui::Context) {
        *self.egui_ctx.write() = Some(ctx);
    }

    pub fn egui_ctx_arc(&self) -> Arc<RwLock<Option<egui::Context>>> {
        self.egui_ctx.clone()
    }

    pub fn map_requires_redraw(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.map_requires_redraw.clone()
    }
}
