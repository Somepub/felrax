pub use decode::decode_loop_software;
pub use felrax_core::camera::RgbaFrame;
pub use felrax_core::camera::decode;
pub use felrax_core::camera::iroh;
pub use felrax_core::camera::rtp;
pub use felrax_core::camera::viewer;
use std::collections::HashMap;
use std::time::Instant;

use eframe::egui::load::SizedTexture;
use eframe::egui::{
    Align, Area, Button, Color32, ColorImage, Context, Frame, Layout, Order, RichText,
    TextureHandle, TextureOptions, Ui, vec2,
};

use felrax_core::camera::iroh::IrohStream;
use felrax_core::camera::rtp::RtpStream;
use felrax_core::camera::viewer::StreamViewer;

#[derive(Clone)]
pub struct StreamInfo {
    pub stream_uid: String,
    pub stream_url: String,
    pub is_rtp: bool,
    pub multicast_group: String,
    pub rtp_port: i32,
    pub callsign: String,
}

struct StreamTile {
    viewer: StreamViewer,
    texture: Option<TextureHandle>,
    frame_count: u64,
    start: Instant,
    last_frame_time: Instant,
    last_fps_time: Instant,
    last_fps_count: u64,
    display_fps: f64,
    label: String,
    callsign: String,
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

pub struct StreamPanel {
    pub streams: HashMap<String, StreamInfo>,
    tiles: HashMap<String, StreamTile>,
    start_attempted: std::collections::HashSet<String>,
    start_failed: HashMap<String, String>,
    callsigns: HashMap<String, String>,
    pending_removal: HashMap<String, Instant>,
    pub fullscreen_uid: Option<String>,
}

impl StreamPanel {
    pub fn new() -> Self {
        Self {
            streams: HashMap::new(),
            tiles: HashMap::new(),
            start_attempted: std::collections::HashSet::new(),
            start_failed: HashMap::new(),
            callsigns: HashMap::new(),
            pending_removal: HashMap::new(),
            fullscreen_uid: None,
        }
    }

    pub fn set_callsign(&mut self, uid: &str, callsign: &str) {
        self.callsigns.insert(uid.to_string(), callsign.to_string());
        if let Some(s) = self.streams.get_mut(uid) {
            s.callsign = callsign.to_string();
        }
    }

    pub fn open_rtp(&mut self, uid: &str, group: &str, port: u16, callsign: &str) {
        let transport = Box::new(RtpStream::new(group, port));
        let viewer = StreamViewer::start(transport, uid);
        self.tiles.insert(
            uid.to_string(),
            StreamTile {
                viewer,
                texture: None,
                frame_count: 0,
                start: Instant::now(),
                last_frame_time: Instant::now(),
                last_fps_time: Instant::now(),
                last_fps_count: 0,
                display_fps: 0.0,
                label: "RTP".to_string(),
                callsign: callsign.to_string(),
            },
        );
    }

    pub fn open_iroh(&mut self, ticket_bytes: Vec<u8>, sender_uid: &str, callsign: &str) {
        let transport = Box::new(IrohStream::new(ticket_bytes, sender_uid.to_string()));
        let viewer = StreamViewer::start(transport, sender_uid);
        self.tiles.insert(
            sender_uid.to_string(),
            StreamTile {
                viewer,
                texture: None,
                frame_count: 0,
                start: Instant::now(),
                last_frame_time: Instant::now(),
                last_fps_time: Instant::now(),
                last_fps_count: 0,
                display_fps: 0.0,
                label: "IROH".to_string(),
                callsign: callsign.to_string(),
            },
        );
    }

    pub fn close(&mut self, uid: &str) {
        if let Some(tile) = self.tiles.remove(uid) {
            tile.viewer.stop();
        }
    }

    pub fn poll_frames(&mut self, ctx: &Context) -> bool {
        let mut changed = false;
        for (uid, tile) in &mut self.tiles {
            let mut last: Option<RgbaFrame> = None;
            let mut drained: u64 = 0;
            while let Ok(f) = tile.viewer.frame_rx.try_recv() {
                last = Some(f);
                drained += 1;
            }
            if let Some(f) = last {
                tile.frame_count += drained;
                tile.last_frame_time = Instant::now();
                let elapsed = tile.last_fps_time.elapsed().as_secs_f64();
                if elapsed >= 2.0 && tile.frame_count > tile.last_fps_count {
                    tile.display_fps = (tile.frame_count - tile.last_fps_count) as f64 / elapsed;
                    tile.last_fps_time = Instant::now();
                    tile.last_fps_count = tile.frame_count;
                }
                tile.texture = Some(ctx.load_texture(
                    format!("stream_{uid}"),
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

    pub fn streams_len(&self) -> usize {
        self.streams.len()
    }

    pub fn upsert_stream(&mut self, sa: &felrax_core::felrax_message::StreamAnnounce) {
        if sa.active {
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
                    callsign: cs.clone(),
                },
            );
            if is_rtp {
                let receiver_dead = matches!(
                    self.tiles
                        .get(&sa.stream_uid)
                        .map(|t| t.viewer.frame_rx.try_recv()),
                    Some(Err(crossbeam_channel::TryRecvError::Disconnected))
                );
                if receiver_dead {
                    log::info!(
                        "RTP receiver for {} is dead, cleaning up for restart",
                        sa.stream_uid
                    );
                    self.tiles.remove(&sa.stream_uid);
                    self.start_attempted.remove(&sa.stream_uid);
                }
                if !self.tiles.contains_key(&sa.stream_uid)
                    && !self.start_attempted.contains(&sa.stream_uid)
                {
                    self.start_attempted.insert(sa.stream_uid.clone());
                    self.open_rtp(&sa.stream_uid, &g, p as u16, &cs);
                }
            }
        } else {
            self.pending_removal
                .entry(sa.stream_uid.clone())
                .or_insert_with(Instant::now);
        }
    }

    pub fn on_iroh_offer(&mut self, ticket_bytes: Vec<u8>, from_uid: &str, callsign: &str) {
        self.pending_removal.remove(from_uid);
        log::info!("IROH offer from={}", from_uid);
        if let Some(existing) = self.tiles.remove(from_uid) {
            existing.viewer.stop();
            log::info!("IROH stopping old stream from {}", from_uid);
        }
        self.callsigns
            .insert(from_uid.to_string(), callsign.to_string());
        self.open_iroh(ticket_bytes, from_uid, callsign);
    }

    pub fn tick_removals(&mut self) {
        let now = Instant::now();
        self.pending_removal.retain(|uid, since| {
            if now.duration_since(*since).as_secs() >= 1 {
                if let Some(tile) = self.tiles.get(uid) {
                    tile.viewer.stop();
                }
                self.streams.remove(uid);
                self.tiles.remove(uid);
                self.start_attempted.remove(uid);
                self.start_failed.remove(uid);
                log::info!("Stream {} deactivated removed", uid);
                false
            } else {
                true
            }
        });
    }

    pub fn show(&mut self, ui: &mut Ui, own_uid: &str) {
        if let Some(ref uid) = self.fullscreen_uid.clone() {
            let screen = ui.ctx().screen_rect();
            Area::new("fullscreen_stream".into())
                .fixed_pos(screen.min)
                .order(Order::Foreground)
                .show(ui.ctx(), |ui| {
                    Frame::dark_canvas(ui.style()).show(ui, |ui| {
                        ui.set_min_size(screen.size());
                        if cfg!(target_os = "android") {
                            ui.add_space(32.0);
                        }
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .button(RichText::new("Close").color(Color32::WHITE))
                                    .clicked()
                                {
                                    self.fullscreen_uid = None;
                                }
                            });
                        });
                        if let Some(tile) = self.tiles.get(uid) {
                            if let Some(tx) = &tile.texture {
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

        if self.streams.is_empty() {
            ui.label(
                RichText::new("No streams available.")
                    .small()
                    .color(Color32::GRAY),
            );
            return;
        }

        for s in self.streams.values().cloned().collect::<Vec<_>>().iter() {
            // Skip our own stream
            if s.stream_uid == own_uid {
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
                            .small_button("Fullscreen")
                            .on_hover_text("Fullscreen")
                            .clicked()
                        {
                            self.fullscreen_uid = Some(s.stream_uid.clone());
                        }
                        let (lbl, col) = if s.is_rtp {
                            ("Local", Color32::from_rgb(100, 200, 100))
                        } else {
                            ("Public", Color32::from_rgb(100, 150, 255))
                        };
                        ui.label(RichText::new(lbl).size(10.0).color(col));
                    });
                });

                if s.is_rtp {
                    if let Some(tile) = self.tiles.get(&s.stream_uid) {
                        if let Some(tx) = &tile.texture {
                            let sz = tx.size_vec2();
                            let a = if sz.y > 0.0 { sz.x / sz.y } else { 1.6 };
                            let w = ui.available_width();
                            ui.image(SizedTexture {
                                id: tx.id(),
                                size: vec2(w, w / a),
                            });
                            let dur = tile.start.elapsed();
                            let freezed = tile.last_frame_time.elapsed().as_secs() > 5;
                            if freezed {
                                ui.label({
                                    RichText::new(format!(
                                        "{} fr ({:.0} fps) FREEZED @ {}",
                                        tile.frame_count,
                                        tile.display_fps,
                                        format_duration(dur.as_secs()),
                                    ))
                                    .size(10.0)
                                    .color(Color32::from_rgb(220, 80, 80))
                                });
                            } else {
                                ui.label({
                                    RichText::new(format!(
                                        "{} fr ({:.0} fps) active {}",
                                        tile.frame_count,
                                        tile.display_fps,
                                        format_duration(dur.as_secs()),
                                    ))
                                    .size(10.0)
                                    .color(Color32::GRAY)
                                });
                            }
                        } else {
                            ui.label(RichText::new("Waiting...").size(10.0).color(Color32::GRAY));
                        }
                    } else if let Some(e) = self.start_failed.get(&s.stream_uid).cloned() {
                        ui.label(
                            RichText::new(format!("Err: {e}"))
                                .size(10.0)
                                .color(Color32::from_rgb(220, 80, 80)),
                        );
                        if ui.button("Retry").clicked() {
                            self.start_attempted.remove(&s.stream_uid);
                            self.start_failed.remove(&s.stream_uid);
                            self.open_rtp(
                                &s.stream_uid,
                                &s.multicast_group,
                                s.rtp_port as u16,
                                &s.callsign,
                            );
                        }
                    } else if ui
                        .add(
                            Button::new(RichText::new("Watch").color(Color32::WHITE))
                                .fill(Color32::from_rgb(40, 120, 200)),
                        )
                        .clicked()
                    {
                        self.start_attempted.insert(s.stream_uid.clone());
                        self.open_rtp(
                            &s.stream_uid,
                            &s.multicast_group,
                            s.rtp_port as u16,
                            &s.callsign,
                        );
                    }
                } else {
                    if let Some(tile) = self.tiles.get(&s.stream_uid) {
                        let dur = tile.start.elapsed();
                        let freezed = tile.last_frame_time.elapsed().as_secs() > 5;
                        if let Some(tx) = &tile.texture {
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
                                        "{} fr ({:.0} fps) FREEZED @ {}",
                                        tile.frame_count,
                                        tile.display_fps,
                                        format_duration(dur.as_secs()),
                                    ))
                                    .size(10.0)
                                    .color(Color32::from_rgb(220, 80, 80))
                                });
                            } else {
                                ui.label({
                                    RichText::new(format!(
                                        "{} fr ({:.0} fps) active {}",
                                        tile.frame_count,
                                        tile.display_fps,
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
                    if self.tiles.get(&s.stream_uid).is_none() {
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
}
