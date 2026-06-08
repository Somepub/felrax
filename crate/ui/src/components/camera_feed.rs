use eframe::egui::{self, Align2, Color32, Layout, RichText, ScrollArea, Ui, Vec2};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[derive(Clone)]
pub struct StreamInfo {
    pub stream_uid: String,
    pub stream_url: String,
    pub is_rtp: bool,
    pub multicast_group: String,
    pub rtp_port: i32,
}

struct RtpStream {
    receiver: crate::rtp_receiver::RtpReceiver,
    texture: Option<egui::TextureHandle>,
    frame_count: u64,
    start: Instant,
}

#[cfg(not(target_os = "android"))]
struct IrohStream {
    frames: crossbeam_channel::Receiver<crate::rtp_receiver::RgbaFrame>,
    stop: Arc<AtomicBool>,
    texture: Option<egui::TextureHandle>,
    frame_count: u64,
    start: Instant,
}

pub struct CameraFeedPanel {
    pub streams: HashMap<String, StreamInfo>,
    rtp: HashMap<String, RtpStream>,
    start_attempted: std::collections::HashSet<String>,
    start_failed: std::collections::HashMap<String, String>,
    #[cfg(not(target_os = "android"))]
    iroh: HashMap<String, IrohStream>,
    camera_fps: i32,
    camera_bitrate: i32,
    camera_width: i32,
    camera_height: i32,
    camera_front: bool,
    camera_iframe: i32,
    settings_open: bool,
}

impl CameraFeedPanel {
    pub fn new() -> Self {
        Self {
            streams: HashMap::new(),
            rtp: HashMap::new(),
            start_attempted: std::collections::HashSet::new(),
            start_failed: std::collections::HashMap::new(),
            #[cfg(not(target_os = "android"))]
            iroh: HashMap::new(),
            camera_fps: 30,
            camera_bitrate: 4_000_000,
            camera_width: 640,
            camera_height: 480,
            camera_front: false,
            camera_iframe: 2,
            settings_open: false,
        }
    }

    /// Upload the latest frame from each receiver as a texture.
    /// Only keeps the last frame per stream — intermediate frames are skipped.
    pub fn poll_frames(&mut self, ctx: &egui::Context) -> bool {
        let mut changed = false;
        #[cfg(not(target_os = "android"))]
        for (uid, s) in &mut self.iroh {
            let mut last: Option<crate::rtp_receiver::RgbaFrame> = None;
            let mut drained: u64 = 0;
            while let Ok(f) = s.frames.try_recv() {
                last = Some(f);
                drained += 1;
            }
            if let Some(f) = last {
                s.frame_count += drained;
                s.texture = Some(ctx.load_texture(
                    format!("iroh_{uid}"),
                    egui::ColorImage::from_rgba_unmultiplied([f.width, f.height], &f.rgba),
                    egui::TextureOptions::LINEAR,
                ));
                changed = true;
            }
        }
        for (uid, s) in &mut self.rtp {
            let mut last: Option<crate::rtp_receiver::RgbaFrame> = None;
            let mut drained: u64 = 0;
            while let Ok(f) = s.receiver.frames.try_recv() {
                last = Some(f);
                drained += 1;
            }
            if let Some(f) = last {
                s.frame_count += drained;
                s.texture = Some(ctx.load_texture(
                    format!("rtp_{uid}"),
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
                && !self.rtp.contains_key(&sa.stream_uid)
                && !self.start_attempted.contains(&sa.stream_uid)
            {
                self.start_rtp(&sa.stream_uid, &g, p as u16);
            }
        } else {
            self.streams.remove(&sa.stream_uid);
            self.rtp.remove(&sa.stream_uid);
            self.start_attempted.remove(&sa.stream_uid);
            self.start_failed.remove(&sa.stream_uid);
            #[cfg(not(target_os = "android"))]
            self.iroh.remove(&sa.stream_uid);
        }
    }

    fn start_rtp(&mut self, uid: &str, group: &str, port: u16) {
        self.start_attempted.insert(uid.to_string());
        match crate::rtp_receiver::RtpReceiver::start(group, port) {
            Ok(r) => {
                self.start_failed.remove(uid);
                self.rtp.insert(
                    uid.to_string(),
                    RtpStream {
                        receiver: r,
                        texture: None,
                        frame_count: 0,
                        start: Instant::now(),
                    },
                );
            }
            Err(e) => {
                self.start_failed.insert(uid.to_string(), e);
            }
        }
    }

    pub fn on_iroh_offer(&mut self, sig: felrax_core::felrax_message::WebRtcSignal) {
        log::info!("IROH offer from={}", sig.from_uid);
        #[cfg(not(target_os = "android"))]
        {
            if let Some(old) = self.iroh.remove(&sig.from_uid) {
                old.stop.store(true, std::sync::atomic::Ordering::SeqCst);
                log::info!("IROH stopping old stream from {}", sig.from_uid);
            }
            let (ft, fr) = crossbeam_channel::bounded(120);
            let stop = Arc::new(AtomicBool::new(false));
            let uid = sig.from_uid.clone();
            let ticket_bytes = match base64::Engine::decode(
                &base64::engine::general_purpose::STANDARD,
                sig.payload.as_bytes(),
            ) {
                Ok(b) => b,
                Err(e) => {
                    log::error!("IROH base64 decode failed from {}: {e}", uid);
                    return;
                }
            };
            let st = stop.clone();
            std::thread::spawn(move || crate::iroh_stream::run_receiver(uid, ticket_bytes, ft, st));
            self.iroh.insert(
                sig.from_uid.clone(),
                IrohStream {
                    frames: fr,
                    stop,
                    texture: None,
                    frame_count: 0,
                    start: Instant::now(),
                },
            );
        }
    }

    /// Push current camera settings to the Android Kotlin layer via JNI.
    /// Called unconditionally every frame so settings are always in sync.
    fn push_camera_settings(&self) {
        #[cfg(target_os = "android")]
        felrax_core::camera::iroh_android::configure_camera(
            self.camera_fps,
            self.camera_bitrate,
            self.camera_width,
            self.camera_height,
            self.camera_front,
            self.camera_iframe,
        );
        let _ = self;
    }

    fn show_camera_settings(&mut self, ui: &mut Ui) {
        if ui
            .selectable_label(self.settings_open, "Settings")
            .clicked()
        {
            self.settings_open = !self.settings_open;
        }
        if !self.settings_open {
            return;
        }
        ui.add_space(2.0);
        let narrow = ui.available_width() < 260.0;
        ui.horizontal(|ui| {
            ui.label("FPS:");
            ui.add(egui::Slider::new(&mut self.camera_fps, 5..=60).step_by(5.0));
        });
        if narrow {
            ui.horizontal(|ui| {
                ui.label("W:");
                ui.add(egui::Slider::new(&mut self.camera_width, 320..=1920).step_by(160.0));
                ui.label("H:");
                ui.add(egui::Slider::new(&mut self.camera_height, 240..=1080).step_by(120.0));
            });
        } else {
            ui.horizontal(|ui| {
                ui.label("Res:");
                ui.add(
                    egui::Slider::new(&mut self.camera_width, 320..=1920)
                        .step_by(160.0)
                        .text("W"),
                );
                ui.add(
                    egui::Slider::new(&mut self.camera_height, 240..=1080)
                        .step_by(120.0)
                        .text("H"),
                );
            });
        }
        ui.horizontal(|ui| {
            ui.label("Bitrate:");
            ui.add(
                egui::Slider::new(&mut self.camera_bitrate, 500_000..=8_000_000).step_by(100_000.0),
            );
        });
        ui.horizontal(|ui| {
            ui.label("I-Frame:");
            ui.add(egui::Slider::new(&mut self.camera_iframe, 1..=10).text("s"));
        });
        ui.horizontal(|ui| {
            ui.label("Camera:");
            ui.selectable_value(&mut self.camera_front, false, "Back");
            ui.selectable_value(&mut self.camera_front, true, "Front");
        });
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        show: bool,
        cs: &mut bool,
        rm: &mut u8,
        duid: &str,
        pb: Option<&felrax_core::plugin::bus::PluginBus>,
    ) {
        if !show {
            return;
        }

        self.push_camera_settings();

        let is_mobile = cfg!(target_os = "android");
        let w = if is_mobile { 260.0 } else { 400.0 };

        egui::Window::new("Camera Feed")
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .resizable(true)
            .collapsible(false)
            .default_width(w)
            .default_height(if is_mobile { 380.0 } else { 480.0 })
            .show(ui.ctx(), |ui| {
                ScrollArea::vertical()
                    .max_height(ui.available_height().max(100.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());

                        // ── Stream (sending) ──────────────────────
                        ui.label(RichText::new("Stream").strong());
                        ui.add_space(2.0);

                        ui.horizontal(|ui| {
                            ui.label("Protocol:");
                            ui.selectable_value(rm, 1, "IROH/QUIC");
                            ui.selectable_value(rm, 0, "RTP/UDP");
                        });
                        self.show_camera_settings(ui);
                        ui.add_space(4.0);

                        let btn_h = if is_mobile { 34.0 } else { 22.0 };
                        let (txt, clr) = if *cs {
                            ("Stop Streaming", Color32::from_rgb(200, 60, 60))
                        } else {
                            ("Start Streaming", Color32::from_rgb(60, 160, 60))
                        };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(txt).color(Color32::WHITE))
                                    .fill(clr)
                                    .min_size(Vec2::new(ui.available_width(), btn_h)),
                            )
                            .clicked()
                        {
                            *cs = !*cs;
                            #[cfg(target_os = "android")]
                            {
                                use felrax_core::camera::android::{GRPC_HOST, GRPC_PORT};
                                let mode_str = if *rm == 0 { "RTP_UDP" } else { "IROH" };
                                let transport = if *rm == 0 {
                                    felrax_core::felrax_message::StreamTransport::RtpUdp
                                } else {
                                    felrax_core::felrax_message::StreamTransport::Webrtc
                                };
                                if *cs {
                                    felrax_core::camera::android::start_capture(duid, mode_str);
                                    if let Some(b) = pb {
                                        felrax_core::camera::announce_stream(
                                            b, duid, GRPC_HOST, GRPC_PORT, transport, true,
                                        );
                                    }
                                } else {
                                    felrax_core::camera::android::stop_capture(mode_str);
                                    if let Some(b) = pb {
                                        felrax_core::camera::announce_stream(
                                            b, duid, GRPC_HOST, GRPC_PORT, transport, false,
                                        );
                                    }
                                }
                            }
                        }

                        ui.separator();

                        // ── Watching ─────────────────────────────
                        if self.streams.is_empty() {
                            ui.label(
                                RichText::new("No streams to watch.")
                                    .small()
                                    .color(Color32::GRAY),
                            );
                            return;
                        }
                        ui.label(RichText::new("Watching").strong());
                        ui.add_space(4.0);

                        for s in self.streams.values().cloned().collect::<Vec<_>>().iter() {
                            ui.group(|ui| {
                                ui.set_min_width(ui.available_width() - 16.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&s.stream_uid)
                                            .size(11.0)
                                            .color(Color32::LIGHT_GRAY),
                                    );
                                    ui.with_layout(
                                        Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let (lbl, col) = if s.is_rtp {
                                                ("RTP", Color32::from_rgb(100, 200, 100))
                                            } else {
                                                ("IROH", Color32::from_rgb(100, 150, 255))
                                            };
                                            ui.label(RichText::new(lbl).size(10.0).color(col));
                                        },
                                    );
                                });

                                if s.is_rtp {
                                    if let Some(st) = self.rtp.get(&s.stream_uid) {
                                        if let Some(tx) = &st.texture {
                                            let sz = tx.size_vec2();
                                            let a = if sz.y > 0.0 { sz.x / sz.y } else { 1.6 };
                                            let w = ui.available_width();
                                            ui.image(egui::load::SizedTexture {
                                                id: tx.id(),
                                                size: egui::vec2(w, w / a),
                                            });
                                            ui.label({
                                                let fps = if st.frame_count > 0 {
                                                    st.frame_count as f64
                                                        / st.start.elapsed().as_secs_f64().max(0.5)
                                                } else {
                                                    0.0
                                                };
                                                RichText::new(format!(
                                                    "{} fr ({:.0} fps)",
                                                    st.frame_count, fps
                                                ))
                                                .size(10.0)
                                                .color(Color32::GRAY)
                                            });
                                        } else {
                                            ui.label(
                                                RichText::new("Waiting...")
                                                    .size(10.0)
                                                    .color(Color32::GRAY),
                                            );
                                        }
                                    } else if let Some(e) =
                                        self.start_failed.get(&s.stream_uid).cloned()
                                    {
                                        ui.label(
                                            RichText::new(format!("Err: {e}"))
                                                .size(10.0)
                                                .color(Color32::from_rgb(220, 80, 80)),
                                        );
                                        if ui.button("Retry").clicked() {
                                            self.start_attempted.remove(&s.stream_uid);
                                            self.start_failed.remove(&s.stream_uid);
                                            self.start_rtp(
                                                &s.stream_uid,
                                                &s.multicast_group,
                                                s.rtp_port as u16,
                                            );
                                        }
                                    } else if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Watch").color(Color32::WHITE),
                                            )
                                            .fill(Color32::from_rgb(40, 120, 200)),
                                        )
                                        .clicked()
                                    {
                                        self.start_rtp(
                                            &s.stream_uid,
                                            &s.multicast_group,
                                            s.rtp_port as u16,
                                        );
                                    }
                                } else {
                                    #[cfg(not(target_os = "android"))]
                                    if let Some(si) = self.iroh.get(&s.stream_uid) {
                                        if let Some(tx) = &si.texture {
                                            let sz = tx.size_vec2();
                                            let a = if sz.y > 0.0 { sz.x / sz.y } else { 1.6 };
                                            let w = ui.available_width();
                                            ui.image(egui::load::SizedTexture {
                                                id: tx.id(),
                                                size: egui::vec2(w, w / a),
                                            });
                                            ui.label({
                                                let fps = if si.frame_count > 0 {
                                                    si.frame_count as f64
                                                        / si.start.elapsed().as_secs_f64().max(0.5)
                                                } else {
                                                    0.0
                                                };
                                                RichText::new(format!(
                                                    "{} fr ({:.0} fps)",
                                                    si.frame_count, fps
                                                ))
                                                .size(10.0)
                                                .color(Color32::GRAY)
                                            });
                                        } else {
                                            ui.label(
                                                RichText::new("Connecting...")
                                                    .size(10.0)
                                                    .color(Color32::GRAY),
                                            );
                                        }
                                    }
                                    #[cfg(not(target_os = "android"))]
                                    if self.iroh.get(&s.stream_uid).is_none() {
                                        ui.label(
                                            RichText::new("Waiting for connection...")
                                                .size(10.0)
                                                .color(Color32::GRAY),
                                        );
                                    }
                                    #[cfg(target_os = "android")]
                                    {
                                        ui.label(
                                            RichText::new("Sending...")
                                                .size(10.0)
                                                .color(Color32::from_rgb(100, 200, 255)),
                                        );
                                    }
                                }
                            });
                            ui.add_space(2.0);
                        }
                    });
            });
    }
}
