use eframe::egui::{self, Align2};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

#[derive(Clone)]
pub struct StreamInfo {
    pub stream_uid: String,
    pub stream_url: String,
    pub is_rtp: bool,
    pub multicast_group: String,
    pub rtp_port: i32,
}

struct InlineStream {
    receiver: crate::rtp_receiver::RtpReceiver,
    texture: Option<egui::TextureHandle>,
}

#[cfg(not(target_os = "android"))]
struct WebRtcStream {
    frames: crossbeam_channel::Receiver<crate::rtp_receiver::RgbaFrame>,
    ice_tx: crossbeam_channel::Sender<String>,
    texture: Option<egui::TextureHandle>,
    stop: Arc<AtomicBool>,
}

pub struct CameraFeedPanel {
    pub streams: HashMap<String, StreamInfo>,
    inline: HashMap<String, InlineStream>,
    start_attempted: std::collections::HashSet<String>,
    start_failed: std::collections::HashMap<String, String>,
    #[cfg(not(target_os = "android"))]
    webrtc: HashMap<String, WebRtcStream>,
    #[cfg(not(target_os = "android"))]
    pending_ice: HashMap<String, Vec<String>>,
    // IROH settings (persisted across frames)
    iroh_fps: i32,
    iroh_bitrate: i32,
    iroh_width: i32,
    iroh_height: i32,
    iroh_front: bool,
}

impl CameraFeedPanel {
    pub fn new() -> Self {
        Self {
            streams: HashMap::new(),
            inline: HashMap::new(),
            start_attempted: std::collections::HashSet::new(),
            start_failed: std::collections::HashMap::new(),
            #[cfg(not(target_os = "android"))]
            webrtc: HashMap::new(),
            #[cfg(not(target_os = "android"))]
            pending_ice: HashMap::new(),
            iroh_fps: 30,
            iroh_bitrate: 4_000_000,
            iroh_width: 640,
            iroh_height: 480,
            iroh_front: false,
        }
    }

    pub fn poll_frames(&mut self, ctx: &egui::Context) -> bool {
        let mut changed = false;
        #[cfg(not(target_os = "android"))]
        for (_uid, s) in &mut self.webrtc {
            while let Ok(f) = s.frames.try_recv() {
                s.texture = Some(ctx.load_texture(
                    format!("webrtc_{_uid}"),
                    egui::ColorImage::from_rgba_unmultiplied([f.width, f.height], &f.rgba),
                    egui::TextureOptions::LINEAR,
                ));
                changed = true;
            }
        }
        for (_uid, s) in &mut self.inline {
            while let Ok(f) = s.receiver.frames.try_recv() {
                s.texture = Some(ctx.load_texture(
                    format!("rtp_{_uid}"),
                    egui::ColorImage::from_rgba_unmultiplied([f.width, f.height], &f.rgba),
                    egui::TextureOptions::LINEAR,
                ));
                changed = true;
            }
        }
        changed
    }

    pub fn streams_empty(&self) -> bool {
        self.streams.is_empty()
    }

    pub fn upsert_stream(&mut self, sa: &felrax_core::felrax_message::StreamAnnounce) {
        if sa.active {
            use felrax_core::felrax_message::StreamTransport;
            let is_rtp = sa.transport == StreamTransport::RtpUdp as i32;
            let g = if sa.multicast_group.is_empty() {
                "239.1.1.100".to_string()
            } else {
                sa.multicast_group.clone()
            };
            let p = if sa.rtp_port == 0 { 5004 } else { sa.rtp_port };
            self.streams.insert(
                sa.stream_uid.clone(),
                StreamInfo {
                    stream_uid: sa.stream_uid.clone(),
                    stream_url: sa.stream_url.clone(),
                    is_rtp,
                    multicast_group: g.clone(),
                    rtp_port: p,
                },
            );
            if is_rtp
                && !self.inline.contains_key(&sa.stream_uid)
                && !self.start_attempted.contains(&sa.stream_uid)
            {
                self.start_inline(&sa.stream_uid, &g, p as u16);
            }
        } else {
            self.streams.remove(&sa.stream_uid);
            self.inline.remove(&sa.stream_uid);
            self.start_attempted.remove(&sa.stream_uid);
            self.start_failed.remove(&sa.stream_uid);
            #[cfg(not(target_os = "android"))]
            self.webrtc.remove(&sa.stream_uid);
        }
    }

    fn start_inline(&mut self, uid: &str, g: &str, p: u16) {
        self.start_attempted.insert(uid.to_string());
        match crate::rtp_receiver::RtpReceiver::start(g, p) {
            Ok(r) => {
                self.start_failed.remove(uid);
                self.inline.insert(
                    uid.to_string(),
                    InlineStream {
                        receiver: r,
                        texture: None,
                    },
                );
            }
            Err(e) => {
                self.start_failed.insert(uid.to_string(), e);
            }
        }
    }

    pub fn on_webrtc_offer(
        &mut self,
        sig: felrax_core::felrax_message::WebRtcSignal,
        _plugin_bus: Option<&felrax_core::plugin::bus::PluginBus>,
    ) {
        #[cfg(not(target_os = "android"))]
        {
            // Stop old viewer if one exists
            if let Some(old) = self.webrtc.remove(&sig.from_uid) {
                old.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let (ft, fr) = crossbeam_channel::bounded(4);
            let stop = Arc::new(AtomicBool::new(false));
            let uid = sig.from_uid.clone();
            // Decode base64-encoded JSON iroh EndpointAddr
            let ticket_bytes = match base64::Engine::decode(
                &base64::engine::general_purpose::STANDARD,
                sig.payload.as_bytes(),
            ) {
                Ok(b) => b,
                Err(e) => {
                    log::error!("iroh base64: {e}");
                    return;
                }
            };
            std::thread::spawn(move || crate::iroh_stream::run_receiver(uid, ticket_bytes, ft));
            self.webrtc.insert(
                sig.from_uid.clone(),
                WebRtcStream {
                    frames: fr,
                    ice_tx: crossbeam_channel::bounded(1).0,
                    texture: None,
                    stop: stop,
                },
            );
        }
    }
    pub fn on_webrtc_answer(&mut self, _: felrax_core::felrax_message::WebRtcSignal) {}
    pub fn on_webrtc_ice(&mut self, sig: felrax_core::felrax_message::WebRtcSignal) {
        #[cfg(not(target_os = "android"))]
        if let Some(s) = self.webrtc.get(&sig.from_uid) {
            let _ = s.ice_tx.try_send(sig.payload);
        } else {
            self.pending_ice
                .entry(sig.from_uid)
                .or_default()
                .push(sig.payload);
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        show: bool,
        cs: &mut bool,
        rm: &mut u8,
        duid: &str,
        pb: Option<&felrax_core::plugin::bus::PluginBus>,
    ) {
        if !show {
            return;
        }
        egui::Window::new("Camera Feed")
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .resizable(true)
            .collapsible(false)
            .default_width(480.0)
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    ui.label("Mode:");
                    ui.selectable_value(rm, 0, "WebRTC");
                    ui.selectable_value(rm, 1, "RTP/UDP");
                    ui.selectable_value(rm, 2, "IROH/QUIC");
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let (l, c) = if *cs {
                        ("Stop", egui::Color32::from_rgb(200, 60, 60))
                    } else {
                        ("Start", egui::Color32::from_rgb(60, 160, 60))
                    };
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new(l).color(egui::Color32::WHITE))
                                .fill(c),
                        )
                        .clicked()
                    {
                        *cs = !*cs;
                        #[cfg(target_os = "android")]
                        {
                            use felrax_core::camera::android::{GRPC_HOST, GRPC_PORT};
                            let m = match *rm {
                                1 => "RTP_UDP",
                                2 => "IROH",
                                _ => "WEBRTC",
                            };
                            if *cs {
                                felrax_core::camera::android::start_capture(duid, m);
                                if let Some(b) = pb {
                                    felrax_core::camera::announce_stream(
                                        b,
                                        duid,
                                        GRPC_HOST,
                                        GRPC_PORT,
                                        if *rm == 1 {
                                            felrax_core::felrax_message::StreamTransport::RtpUdp
                                        } else {
                                            felrax_core::felrax_message::StreamTransport::Webrtc
                                        },
                                        true,
                                    );
                                }
                            } else {
                                felrax_core::camera::android::stop_capture(m);
                                if let Some(b) = pb {
                                    felrax_core::camera::announce_stream(
                                        b,
                                        duid,
                                        GRPC_HOST,
                                        GRPC_PORT,
                                        if *rm == 1 {
                                            felrax_core::felrax_message::StreamTransport::RtpUdp
                                        } else {
                                            felrax_core::felrax_message::StreamTransport::Webrtc
                                        },
                                        false,
                                    );
                                }
                            }
                        }
                    }
                });
                ui.separator();
                // IROH/QUIC camera settings
                if *rm == 2 {
                    ui.label(egui::RichText::new("IROH Camera Settings").strong());
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label("FPS:");
                        ui.add(egui::Slider::new(&mut self.iroh_fps, 5..=60).step_by(5.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Res:");
                        ui.add(
                            egui::Slider::new(&mut self.iroh_width, 320..=1920)
                                .step_by(160.0)
                                .text("W"),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.iroh_height, 240..=1080)
                                .step_by(120.0)
                                .text("H"),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("Bitrate:");
                        ui.add(
                            egui::Slider::new(&mut self.iroh_bitrate, 500_000..=8_000_000)
                                .step_by(100_000.0)
                                .text("bps"),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("Camera:");
                        ui.selectable_value(&mut self.iroh_front, false, "Back");
                        ui.selectable_value(&mut self.iroh_front, true, "Front");
                    });
                    #[cfg(target_os = "android")]
                    felrax_core::camera::iroh_android::configure_iroh(
                        self.iroh_fps,
                        self.iroh_bitrate,
                        self.iroh_width,
                        self.iroh_height,
                        self.iroh_front,
                    );
                }
                ui.separator();
                if self.streams.is_empty() {
                    ui.label("No active streams.");
                    return;
                }
                for s in self.streams.values().cloned().collect::<Vec<_>>().iter() {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&s.stream_uid)
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(if s.is_rtp {
                                            "RTP"
                                        } else {
                                            "WebRTC"
                                        })
                                        .small()
                                        .color(
                                            if s.is_rtp {
                                                egui::Color32::from_rgb(100, 200, 100)
                                            } else {
                                                egui::Color32::from_rgb(100, 150, 255)
                                            },
                                        ),
                                    );
                                },
                            );
                        });
                        if s.is_rtp {
                            if let Some(st) = self.inline.get(&s.stream_uid) {
                                if let Some(tx) = &st.texture {
                                    let sz = tx.size_vec2();
                                    let a = if sz.y > 0.0 { sz.x / sz.y } else { 16.0 / 9.0 };
                                    ui.image(egui::load::SizedTexture {
                                        id: tx.id(),
                                        size: egui::vec2(
                                            ui.available_width(),
                                            ui.available_width() / a,
                                        ),
                                    });
                                } else {
                                    ui.label(
                                        egui::RichText::new("Waiting...")
                                            .small()
                                            .color(egui::Color32::GRAY),
                                    );
                                }
                            } else if let Some(e) = self.start_failed.get(&s.stream_uid).cloned() {
                                ui.label(
                                    egui::RichText::new(format!("Err: {e}"))
                                        .small()
                                        .color(egui::Color32::from_rgb(220, 80, 80)),
                                );
                                if ui.button("Retry").clicked() {
                                    self.start_attempted.remove(&s.stream_uid);
                                    self.start_failed.remove(&s.stream_uid);
                                    self.start_inline(
                                        &s.stream_uid,
                                        &s.multicast_group,
                                        s.rtp_port as u16,
                                    );
                                }
                            } else {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("Watch")
                                                .color(egui::Color32::WHITE),
                                        )
                                        .fill(egui::Color32::from_rgb(40, 120, 200)),
                                    )
                                    .clicked()
                                {
                                    self.start_inline(
                                        &s.stream_uid,
                                        &s.multicast_group,
                                        s.rtp_port as u16,
                                    );
                                }
                            }
                        } else {
                            #[cfg(not(target_os = "android"))]
                            if let Some(ws) = self.webrtc.get(&s.stream_uid) {
                                if let Some(tx) = &ws.texture {
                                    let sz = tx.size_vec2();
                                    let a = if sz.y > 0.0 { sz.x / sz.y } else { 16.0 / 9.0 };
                                    ui.image(egui::load::SizedTexture {
                                        id: tx.id(),
                                        size: egui::vec2(
                                            ui.available_width(),
                                            ui.available_width() / a,
                                        ),
                                    });
                                } else {
                                    ui.label(
                                        egui::RichText::new("IROH/QUIC connecting...")
                                            .small()
                                            .color(egui::Color32::GRAY),
                                    );
                                }
                            } else {
                                // No WebRTC session yet — just show waiting
                                ui.label(
                                    egui::RichText::new("Connecting via iroh/QUIC...")
                                        .small()
                                        .color(egui::Color32::GRAY),
                                );
                            }
                        }
                    });
                    ui.add_space(4.0);
                }
            });
    }
}
