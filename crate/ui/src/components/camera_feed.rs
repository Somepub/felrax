use eframe::egui::load::SizedTexture;
use eframe::egui::{
    Align, Area, Button, Color32, ColorImage, ComboBox, Context, Frame, Id, Layout, Order,
    RichText, Slider, TextureHandle, TextureOptions, Ui, Vec2, Window, vec2,
};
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
    pub callsign: String,
}

struct RtpStream {
    receiver: crate::rtp_receiver::RtpReceiver,
    texture: Option<TextureHandle>,
    frame_count: u64,
    start: Instant,
    last_frame_time: Instant,
    last_fps_time: Instant,
    last_fps_count: u64,
    display_fps: f64,
}

struct IrohStream {
    frames: crossbeam_channel::Receiver<crate::rtp_receiver::RgbaFrame>,
    stop: Arc<AtomicBool>,
    ticket: Vec<u8>,
    texture: Option<TextureHandle>,
    frame_count: u64,
    start: Instant,
    last_frame_time: Instant,
    last_fps_time: Instant,
    last_fps_count: u64,
    display_fps: f64,
}

fn format_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h{m:02}m{s:02}s")
    } else if m > 0 {
        format!("{m}m{s:02}s")
    } else {
        format!("{s}s")
    }
}

pub struct CameraFeedPanel {
    pub streams: HashMap<String, StreamInfo>,
    rtp: HashMap<String, RtpStream>,
    start_attempted: std::collections::HashSet<String>,
    start_failed: std::collections::HashMap<String, String>,
    iroh: HashMap<String, IrohStream>,
    camera_fps: i32,
    camera_bitrate: i32,
    camera_width: i32,
    camera_height: i32,
    camera_front: bool,
    camera_iframe: i32,
    settings_open: bool,
    camera_max_fps: i32,
    #[cfg(not(target_os = "android"))]
    camera_device: usize,
    #[cfg(not(target_os = "android"))]
    camera_device_list: Vec<String>,
    mode: u8, // 0 = Stream, 1 = Watch
    callsigns: HashMap<String, String>,
    pending_removal: HashMap<String, Instant>,
    last_announce: Option<Instant>,
    fullscreen_uid: Option<String>,
    preview_open: bool,
    preview_frames: Option<crossbeam_channel::Receiver<crate::rtp_receiver::RgbaFrame>>,
    preview_stop: Option<Arc<AtomicBool>>,
    preview_texture: Option<TextureHandle>,
}

impl CameraFeedPanel {
    pub fn new() -> Self {
        Self {
            streams: HashMap::new(),
            rtp: HashMap::new(),
            start_attempted: std::collections::HashSet::new(),
            start_failed: std::collections::HashMap::new(),
            iroh: HashMap::new(),
            camera_fps: 30,
            camera_bitrate: 4_000_000,
            camera_width: 640,
            camera_height: 480,
            camera_front: false,
            camera_iframe: 1,
            settings_open: false,
            camera_max_fps: felrax_core::camera::get_max_fps(),
            #[cfg(not(target_os = "android"))]
            camera_device: 0,
            #[cfg(not(target_os = "android"))]
            camera_device_list: Vec::new(),
            mode: 0,
            callsigns: HashMap::new(),
            pending_removal: HashMap::new(),
            last_announce: None,
            fullscreen_uid: None,
            preview_open: true,
            preview_frames: None,
            preview_stop: None,
            preview_texture: None,
        }
    }

    /// Set a callsign to show friendly names in the watch list.
    pub fn set_callsign(&mut self, uid: &str, callsign: &str) {
        self.callsigns.insert(uid.to_string(), callsign.to_string());
        if let Some(s) = self.streams.get_mut(uid) {
            s.callsign = callsign.to_string();
        }
    }

    /// Upload the latest frame from each receiver as a texture.
    /// Only keeps the last frame per stream — intermediate frames are skipped.
    pub fn poll_frames(&mut self, ctx: &Context) -> bool {
        let mut changed = false;
        let mut dead_iroh: Vec<String> = Vec::new();
        // PERF: frame draining + ctx.load_texture (expensive GPU upload per stream)
        for (uid, s) in &mut self.iroh {
            let mut last: Option<crate::rtp_receiver::RgbaFrame> = None;
            let mut drained: u64 = 0;
            loop {
                match s.frames.try_recv() {
                    Ok(f) => {
                        last = Some(f);
                        drained += 1;
                    }
                    Err(crossbeam_channel::TryRecvError::Empty) => break,
                    Err(crossbeam_channel::TryRecvError::Disconnected) => {
                        dead_iroh.push(uid.clone());
                        break;
                    }
                }
            }
            if let Some(f) = last {
                s.frame_count += drained;
                s.last_frame_time = Instant::now();
                let elapsed = s.last_fps_time.elapsed().as_secs_f64();
                if elapsed >= 2.0 && s.frame_count > s.last_fps_count {
                    s.display_fps = (s.frame_count - s.last_fps_count) as f64 / elapsed;
                    s.last_fps_time = Instant::now();
                    s.last_fps_count = s.frame_count;
                }
                s.texture = Some(ctx.load_texture(
                    format!("iroh_{uid}"),
                    ColorImage::from_rgba_unmultiplied([f.width, f.height], &f.rgba),
                    TextureOptions::LINEAR,
                ));
                changed = true;
            }
        }
        for uid in &dead_iroh {
            self.iroh.remove(uid);
            self.streams.remove(uid);
            self.start_attempted.remove(uid);
            self.start_failed.remove(uid);
            log::info!("IROH stream {} closed — cleaned up", uid);
            changed = true;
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
                s.last_frame_time = Instant::now();
                let elapsed = s.last_fps_time.elapsed().as_secs_f64();
                if elapsed >= 2.0 && s.frame_count > s.last_fps_count {
                    s.display_fps = (s.frame_count - s.last_fps_count) as f64 / elapsed;
                    s.last_fps_time = Instant::now();
                    s.last_fps_count = s.frame_count;
                }
                s.texture = Some(ctx.load_texture(
                    format!("rtp_{uid}"),
                    ColorImage::from_rgba_unmultiplied([f.width, f.height], &f.rgba),
                    TextureOptions::LINEAR,
                ));
                changed = true;
            }
        }
        // Drain local preview frames
        if let Some(ref fr) = self.preview_frames {
            let mut last: Option<crate::rtp_receiver::RgbaFrame> = None;
            while let Ok(f) = fr.try_recv() {
                last = Some(f);
            }
            if let Some(f) = last {
                self.preview_texture = Some(ctx.load_texture(
                    "preview_stream",
                    ColorImage::from_rgba_unmultiplied([f.width, f.height], &f.rgba),
                    TextureOptions::LINEAR,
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
            // Cancel pending removal if the stream is active again
            self.pending_removal.remove(&sa.stream_uid);

            use felrax_core::felrax_message::StreamTransport;
            let is_rtp = sa.transport == StreamTransport::RtpUdp as i32;
            let g = if sa.multicast_group.is_empty() {
                "239.1.1.100".to_string()
            } else {
                sa.multicast_group.clone()
            };
            let p = if sa.rtp_port == 0 { 5004 } else { sa.rtp_port };
            let cs = self
                .callsigns
                .get(&sa.stream_uid)
                .cloned()
                .unwrap_or_else(|| sa.stream_uid.clone());
            self.streams.insert(
                sa.stream_uid.clone(),
                StreamInfo {
                    stream_uid: sa.stream_uid.clone(),
                    stream_url: sa.stream_url.clone(),
                    is_rtp,
                    multicast_group: g.clone(),
                    rtp_port: p,
                    callsign: cs,
                },
            );
            if is_rtp {
                // Detect dead RTP receivers so reconnection can proceed
                let receiver_dead = matches!(
                    self.rtp
                        .get(&sa.stream_uid)
                        .map(|r| r.receiver.frames.try_recv()),
                    Some(Err(crossbeam_channel::TryRecvError::Disconnected))
                );
                if receiver_dead {
                    log::info!(
                        "RTP receiver for {} is dead, cleaning up for restart",
                        sa.stream_uid
                    );
                    self.rtp.remove(&sa.stream_uid);
                    self.start_attempted.remove(&sa.stream_uid);
                }
                if !self.rtp.contains_key(&sa.stream_uid)
                    && !self.start_attempted.contains(&sa.stream_uid)
                {
                    self.start_rtp(&sa.stream_uid, &g, p as u16);
                }
            }
        } else {
            // Don't remove immediately — wait 1s for a reconnect to arrive.
            // Use or_insert to avoid resetting the timer on re-announcements.
            self.pending_removal
                .entry(sa.stream_uid.clone())
                .or_insert_with(Instant::now);
        }
    }

    /// Tick grace periods — remove streams whose deactivation timed out.
    pub fn tick_removals(&mut self) {
        let now = Instant::now();
        self.pending_removal.retain(|uid, since| {
            // Wait 1 second for reconnect, then remove
            if now.duration_since(*since).as_secs() >= 1 {
                if let Some(rtp) = self.rtp.get_mut(uid) {
                    rtp.receiver.stop();
                }
                if let Some(iroh) = self.iroh.get(uid) {
                    iroh.stop.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                self.streams.remove(uid);
                self.rtp.remove(uid);
                self.iroh.remove(uid);
                self.start_attempted.remove(uid);
                self.start_failed.remove(uid);
                log::info!("Stream {} deactivated — removed", uid);
                false
            } else {
                true
            }
        });
    }

    /// Start the local camera preview decoder.
    /// NAL units arrive via JNI → push_preview_nal → global channel → software decode.
    fn start_preview_decoder(&mut self, duid: &str) {
        if let Some(ref stop) = self.preview_stop {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let nal_rx = felrax_core::camera::start_preview();
        let (frame_tx, frame_rx) = crossbeam_channel::bounded::<crate::rtp_receiver::RgbaFrame>(60);
        let stop = Arc::new(AtomicBool::new(false));
        let uid = format!("preview-{duid}");
        let st = stop.clone();
        // PERF: software decode thread — simpler and avoids Android HW decoder lifecycle issues
        std::thread::spawn(move || {
            crate::decode::decode_loop_software(nal_rx, frame_tx, &uid, st);
        });
        self.preview_frames = Some(frame_rx);
        self.preview_stop = Some(stop);
    }

    fn stop_preview_decoder(&mut self) {
        if let Some(ref stop) = self.preview_stop {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.preview_frames = None;
        self.preview_stop = None;
        self.preview_texture = None;
        felrax_core::camera::stop_preview();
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
                        last_frame_time: Instant::now(),
                        last_fps_time: Instant::now(),
                        last_fps_count: 0,
                        display_fps: 0.0,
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
        let ticket_bytes = match base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            sig.payload.as_bytes(),
        ) {
            Ok(b) => b,
            Err(e) => {
                log::error!("IROH base64 decode failed from {}: {e}", sig.from_uid);
                return;
            }
        };
        if let Some(existing) = self.iroh.remove(&sig.from_uid) {
            existing
                .stop
                .store(true, std::sync::atomic::Ordering::SeqCst);
            log::info!("IROH stopping old stream from {}", sig.from_uid);
        }
        let (ft, fr) = crossbeam_channel::bounded(240);
        let stop = Arc::new(AtomicBool::new(false));
        let uid = sig.from_uid.clone();
        let ticket = ticket_bytes.clone();
        let st = stop.clone();
        std::thread::spawn(move || crate::decode::run_receiver(uid, ticket_bytes, ft, st));
        self.iroh.insert(
            sig.from_uid.clone(),
            IrohStream {
                frames: fr,
                stop,
                ticket,
                texture: None,
                frame_count: 0,
                start: Instant::now(),
                last_frame_time: Instant::now(),
                last_fps_time: Instant::now(),
                last_fps_count: 0,
                display_fps: 0.0,
            },
        );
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

    fn show_stream_settings(&mut self, ui: &mut Ui) {
        let screen = ui.ctx().screen_rect();
        let narrow = cfg!(target_os = "android") && screen.height() > screen.width();
        self.camera_max_fps = felrax_core::camera::get_max_fps();
        if self.camera_fps > self.camera_max_fps {
            self.camera_fps = self.camera_max_fps;
        }

        fn row(ui: &mut Ui, narrow: bool, label: &str, f: impl FnOnce(&mut Ui)) {
            if narrow {
                ui.label(label);
                f(ui);
            } else {
                ui.horizontal(|ui| {
                    ui.label(label);
                    f(ui);
                });
            }
        }

        row(ui, narrow, "FPS:", |ui| {
            ui.add(Slider::new(&mut self.camera_fps, 5..=self.camera_max_fps).step_by(5.0));
        });
        row(ui, narrow, "Res:", |ui| {
            ui.add(
                Slider::new(&mut self.camera_width, 320..=1920)
                    .step_by(160.0)
                    .text("W"),
            );
            ui.add(
                Slider::new(&mut self.camera_height, 240..=1080)
                    .step_by(120.0)
                    .text("H"),
            );
        });
        row(ui, narrow, "Bitrate:", |ui| {
            let opts: &[(i32, &str)] = &[
                (1_000_000, "Low"),
                (2_500_000, "Medium"),
                (4_000_000, "High"),
                (8_000_000, "Ultra"),
            ];
            let label = opts
                .iter()
                .find(|(v, _)| *v == self.camera_bitrate)
                .map(|(_, l)| *l)
                .unwrap_or("High");
            ComboBox::from_id_salt("bitrate")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for &(val, lbl) in opts {
                        ui.selectable_value(&mut self.camera_bitrate, val, lbl);
                    }
                });
        });
        row(ui, narrow, "Quality:", |ui| {
            let opts = [(1, "Speed"), (2, "Balanced"), (5, "Smaller")];
            let label = opts
                .iter()
                .find(|(v, _)| *v == self.camera_iframe)
                .map(|(_, l)| *l)
                .unwrap_or("Balanced");
            ComboBox::from_id_salt("iframe_quality")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for &(val, lbl) in &opts {
                        ui.selectable_value(&mut self.camera_iframe, val, lbl);
                    }
                });
        });
        row(ui, narrow, "Camera:", |ui| {
            #[cfg(target_os = "android")]
            {
                ui.selectable_value(&mut self.camera_front, false, "Back");
                ui.selectable_value(&mut self.camera_front, true, "Front");
            }
            #[cfg(not(target_os = "android"))]
            {
                if self.camera_device_list.is_empty() {
                    self.camera_device_list = crate::camera::list_cameras();
                }
                if self.camera_device_list.is_empty() {
                    ui.label("No webcam found");
                } else {
                    ComboBox::from_id_salt("camera_device")
                        .selected_text(
                            self.camera_device_list
                                .get(self.camera_device)
                                .cloned()
                                .unwrap_or_else(|| "Select camera".into()),
                        )
                        .show_ui(ui, |ui| {
                            for (i, name) in self.camera_device_list.iter().enumerate() {
                                ui.selectable_value(&mut self.camera_device, i, name);
                            }
                        });
                }
            }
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
        if let Some(ref uid) = self.fullscreen_uid.clone() {
            let screen = ui.ctx().screen_rect();
            Area::new("fullscreen_stream".into())
                .fixed_pos(screen.min)
                .order(Order::Foreground)
                .show(ui.ctx(), |ui| {
                    Frame::dark_canvas(ui.style()).show(ui, |ui| {
                        ui.set_min_size(screen.size());
                        if cfg!(target_os = "android") {
                            ui.add_space(32.0); // clear status bar
                        }
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .button(RichText::new("✕ Close").color(Color32::WHITE))
                                    .clicked()
                                {
                                    self.fullscreen_uid = None;
                                }
                            });
                        });
                        if let Some(si) = self.rtp.get(uid) {
                            if let Some(tx) = &si.texture {
                                let sz = tx.size_vec2();
                                let available = ui.available_size();
                                let a = if sz.y > 0.0 { sz.x / sz.y } else { 1.6 };
                                let max_h = (available.y - 4.0).max(1.0);
                                let w = max_h * a;
                                if w > available.x {
                                    let h2 = (available.x / a).max(1.0);
                                    ui.image(SizedTexture {
                                        id: tx.id(),
                                        size: vec2(available.x, h2),
                                    });
                                } else {
                                    let pad = ((available.x - w) / 2.0).max(0.0);
                                    ui.add_space(pad);
                                    ui.image(SizedTexture {
                                        id: tx.id(),
                                        size: vec2(w, max_h),
                                    });
                                }
                            }
                        } else if let Some(si) = self.iroh.get(uid) {
                            if let Some(tx) = &si.texture {
                                let sz = tx.size_vec2();
                                let available = ui.available_size();
                                let a = if sz.y > 0.0 { sz.x / sz.y } else { 1.6 };
                                let max_h = (available.y - 4.0).max(1.0);
                                let w = max_h * a;
                                if w > available.x {
                                    let h2 = (available.x / a).max(1.0);
                                    ui.image(SizedTexture {
                                        id: tx.id(),
                                        size: vec2(available.x, h2),
                                    });
                                } else {
                                    let pad = ((available.x - w) / 2.0).max(0.0);
                                    ui.add_space(pad);
                                    ui.image(SizedTexture {
                                        id: tx.id(),
                                        size: vec2(w, max_h),
                                    });
                                }
                            }
                        }
                    });
                });
            return;
        }

        if !show {
            return;
        }

        self.push_camera_settings();

        let is_mobile = cfg!(target_os = "android");

        let mut window = Window::new("Camera Feed")
            .id(Id::new("camera_feed_v2"))
            .default_pos([100.0, 100.0])
            .movable(true)
            .resizable(true)
            .collapsible(false);

        if !is_mobile {
            window = window.default_width(350.0);
        }

        window.show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.mode, 0, "Stream");
                        ui.selectable_value(&mut self.mode, 1, "Watch");
                    });
                    ui.separator();

                    if self.mode == 0 {
                        ui.label(RichText::new("Stream").strong());
                        ui.add_space(2.0);

                        let narrow = cfg!(target_os = "android")
                            && ui.ctx().screen_rect().height() > ui.ctx().screen_rect().width();
                        if narrow {
                            ui.label("Protocol:");
                        }
                        ui.horizontal(|ui| {
                            if !narrow {
                                ui.label("Protocol:");
                            }
                            ui.selectable_value(rm, 1, "IROH");
                            ui.selectable_value(rm, 0, "RTP");
                        });
                        self.show_stream_settings(ui);
                        ui.add_space(4.0);

                        let btn_h = if is_mobile { 34.0 } else { 22.0 };
                        let (txt, clr) = if *cs {
                            ("Stop Streaming", Color32::from_rgb(200, 60, 60))
                        } else {
                            ("Start Streaming", Color32::from_rgb(60, 160, 60))
                        };
                        if ui
                            .with_layout(Layout::top_down(Align::Center), |ui| {
                                ui.add(
                                    Button::new(RichText::new(txt).color(Color32::WHITE))
                                        .fill(clr)
                                        .min_size(Vec2::new(200.0, btn_h)),
                                )
                            })
                            .inner
                            .clicked()
                        {
                            *cs = !*cs;
                            // Preview decoder: only start if panel will be open
                            if *cs && self.preview_open {
                                self.start_preview_decoder(duid);
                            } else {
                                self.stop_preview_decoder();
                            }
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
                            #[cfg(not(target_os = "android"))]
                            {
                                if *cs {
                                    crate::camera::start_capture(
                                        self.camera_device,
                                        self.camera_width as u32,
                                        self.camera_height as u32,
                                        self.camera_fps as u32,
                                    );
                                } else {
                                    crate::camera::stop_capture();
                                }
                                let transport = if *rm == 0 {
                                    felrax_core::felrax_message::StreamTransport::RtpUdp
                                } else {
                                    felrax_core::felrax_message::StreamTransport::Webrtc
                                };
                                if let Some(b) = pb {
                                    felrax_core::camera::announce_stream(
                                        b, duid, "", 0, transport, *cs,
                                    );
                                }
                            }
                        }
                        // Re-announce every 5s for late-joining viewers
                        if *cs && pb.is_some() {
                            let now = Instant::now();
                            let reannounce = match self.last_announce {
                                Some(t) => now.duration_since(t).as_secs() >= 5,
                                None => true,
                            };
                            if reannounce {
                                self.last_announce = Some(now);
                                let transport = if *rm == 0 {
                                    felrax_core::felrax_message::StreamTransport::RtpUdp
                                } else {
                                    felrax_core::felrax_message::StreamTransport::Webrtc
                                };
                                if let Some(b) = pb {
                                    #[cfg(target_os = "android")]
                                    let (host, port) = (
                                        felrax_core::camera::android::GRPC_HOST,
                                        felrax_core::camera::android::GRPC_PORT,
                                    );
                                    #[cfg(not(target_os = "android"))]
                                    let (host, port) = ("", 0);
                                    felrax_core::camera::announce_stream(
                                        b, duid, host, port, transport, true,
                                    );
                                }
                            }
                        }

                        if *cs {
                            ui.add_space(6.0);
                            ui.separator();
                            ui.horizontal(|ui| {
                                let arrow = if self.preview_open { "▼" } else { "▶" };
                                if ui
                                    .selectable_label(self.preview_open, format!("{arrow} Preview"))
                                    .clicked()
                                {
                                    self.preview_open = !self.preview_open;
                                    if self.preview_open {
                                        self.start_preview_decoder(duid);
                                    } else {
                                        self.stop_preview_decoder();
                                    }
                                }
                            });
                            if self.preview_open {
                                // PERF: request_repaint loop keeps preview live at display refresh rate
                                if let Some(ref tx) = self.preview_texture {
                                    let sz = tx.size_vec2();
                                    let a = if sz.y > 0.0 { sz.x / sz.y } else { 1.6 };
                                    let avail_w = ui.available_width();
                                    ui.image(SizedTexture {
                                        id: tx.id(),
                                        size: vec2(avail_w, avail_w / a),
                                    });
                                    ui.ctx().request_repaint();
                                } else if self.preview_frames.is_some() {
                                    ui.label(
                                        RichText::new("Waiting for frames...")
                                            .size(10.0)
                                            .color(Color32::GRAY),
                                    );
                                    ui.ctx().request_repaint();
                                } else {
                                    ui.label(
                                        RichText::new("Preview not started")
                                            .size(10.0)
                                            .color(Color32::GRAY),
                                    );
                                }
                            }
                        }
                    } else {
                        if self.streams.is_empty() {
                            ui.label(
                                RichText::new("No streams available.")
                                    .small()
                                    .color(Color32::GRAY),
                            );
                            return;
                        }

                        for s in self.streams.values().cloned().collect::<Vec<_>>().iter() {
                            // Skip our own stream — IROH can't connect to itself
                            if s.stream_uid == duid {
                                continue;
                            }
                            let display_name = if s.callsign != s.stream_uid {
                                format!("{} Stream", s.callsign)
                            } else {
                                format!("{} Stream", &s.stream_uid[..s.stream_uid.len().min(8)])
                            };

                            ui.group(|ui| {
                                ui.set_min_width(ui.available_width() - 16.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&display_name).strong());
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .small_button("⛶")
                                            .on_hover_text("Fullscreen")
                                            .clicked()
                                        {
                                            self.fullscreen_uid = Some(s.stream_uid.clone());
                                        }
                                        let (lbl, col) = if s.is_rtp {
                                            ("RTP", Color32::from_rgb(100, 200, 100))
                                        } else {
                                            ("IROH", Color32::from_rgb(100, 150, 255))
                                        };
                                        ui.label(RichText::new(lbl).size(10.0).color(col));
                                    });
                                });

                                if s.is_rtp {
                                    if let Some(st) = self.rtp.get(&s.stream_uid) {
                                        if let Some(tx) = &st.texture {
                                            let sz = tx.size_vec2();
                                            let a = if sz.y > 0.0 { sz.x / sz.y } else { 1.6 };
                                            let w = ui.available_width();
                                            ui.image(SizedTexture {
                                                id: tx.id(),
                                                size: vec2(w, w / a),
                                            });
                                            let dur = st.start.elapsed();
                                            let freezed =
                                                st.last_frame_time.elapsed().as_secs() > 5;
                                            if freezed {
                                                ui.label({
                                                    RichText::new(format!(
                                                        "{} fr ({:.0} fps) — FREEZED @ {}",
                                                        st.frame_count,
                                                        st.display_fps,
                                                        format_duration(dur.as_secs()),
                                                    ))
                                                    .size(10.0)
                                                    .color(Color32::from_rgb(220, 80, 80))
                                                });
                                            } else {
                                                ui.label({
                                                    RichText::new(format!(
                                                        "{} fr ({:.0} fps) — active {}",
                                                        st.frame_count,
                                                        st.display_fps,
                                                        format_duration(dur.as_secs()),
                                                    ))
                                                    .size(10.0)
                                                    .color(Color32::GRAY)
                                                });
                                            }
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
                                            Button::new(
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
                                    if let Some(si) = self.iroh.get(&s.stream_uid) {
                                        let dur = si.start.elapsed();
                                        let freezed = si.last_frame_time.elapsed().as_secs() > 5;
                                        if let Some(tx) = &si.texture {
                                            let sz = tx.size_vec2();
                                            let a = if sz.y > 0.0 { sz.x / sz.y } else { 1.6 };
                                            let w = ui.available_width();
                                            ui.image(SizedTexture {
                                                id: tx.id(),
                                                size: vec2(w, w / a),
                                            });
                                            if freezed {
                                                ui.label({
                                                    RichText::new(format!(
                                                        "{} fr ({:.0} fps) — FREEZED @ {}",
                                                        si.frame_count,
                                                        si.display_fps,
                                                        format_duration(dur.as_secs()),
                                                    ))
                                                    .size(10.0)
                                                    .color(Color32::from_rgb(220, 80, 80))
                                                });
                                            } else {
                                                ui.label({
                                                    RichText::new(format!(
                                                        "{} fr ({:.0} fps) — active {}",
                                                        si.frame_count,
                                                        si.display_fps,
                                                        format_duration(dur.as_secs()),
                                                    ))
                                                    .size(10.0)
                                                    .color(Color32::GRAY)
                                                });
                                            }
                                        } else {
                                            ui.label(
                                                RichText::new("Connecting...")
                                                    .size(10.0)
                                                    .color(Color32::GRAY),
                                            );
                                        }
                                    }
                                    if self.iroh.get(&s.stream_uid).is_none() {
                                        ui.label(
                                            RichText::new("Waiting for connection...")
                                                .size(10.0)
                                                .color(Color32::GRAY),
                                        );
                                    }
                                }
                            });
                            ui.add_space(2.0);
                        }
                    }
                });
            });
        });
    }
}
