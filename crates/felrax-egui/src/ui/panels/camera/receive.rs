use crate::ui::components::tokens::*;
pub use decode::decode_loop_software;
use eframe::egui::{
    Align, Area, Color32, ColorImage, Context, Frame, Layout, Order, RichText, TextureHandle,
    TextureOptions, Ui,
};
pub use felrax_core::camera::RgbaFrame;
pub use felrax_core::camera::decode;
use felrax_core::camera::iroh::IrohStream;
use felrax_core::camera::rtp::RtpStream;
use felrax_core::camera::viewer::StreamViewer;
use std::collections::{HashMap, HashSet};
use web_time::Instant;

use crate::ui::components::{
    ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentMedia, TextureFit, UiIcon,
    UiTheme,
};

#[derive(Clone)]
pub struct StreamInfo {
    pub stream_uid: String,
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
}

pub struct StreamPanel {
    pub streams: HashMap<String, StreamInfo>,
    tiles: HashMap<String, StreamTile>,
    start_attempted: HashSet<String>,
    start_failed: HashMap<String, String>,
    callsigns: HashMap<String, String>,
    pending_removal: HashMap<String, Instant>,
    pub fullscreen_uid: Option<String>,
}

#[expect(
    dead_code,
    reason = "stream announcements and IROH offers are injected by platform integrations"
)]
impl StreamPanel {
    pub fn new() -> Self {
        Self {
            streams: HashMap::new(),
            tiles: HashMap::new(),
            start_attempted: HashSet::new(),
            start_failed: HashMap::new(),
            callsigns: HashMap::new(),
            pending_removal: HashMap::new(),
            fullscreen_uid: None,
        }
    }

    pub fn set_callsign(&mut self, uid: &str, callsign: &str) {
        self.callsigns.insert(uid.to_owned(), callsign.to_owned());

        if let Some(stream) = self.streams.get_mut(uid) {
            stream.callsign = callsign.to_owned();
        }
    }

    pub fn open_rtp(&mut self, uid: &str, group: &str, port: u16) {
        let transport = Box::new(RtpStream::new(group, port));
        let viewer = StreamViewer::start(transport, uid);

        self.tiles.insert(
            uid.to_owned(),
            StreamTile {
                viewer,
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

    pub fn open_iroh(&mut self, ticket_bytes: Vec<u8>, sender_uid: &str) {
        let transport = Box::new(IrohStream::new(ticket_bytes, sender_uid.to_owned()));
        let viewer = StreamViewer::start(transport, sender_uid);

        self.tiles.insert(
            sender_uid.to_owned(),
            StreamTile {
                viewer,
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

    pub fn close(&mut self, uid: &str) {
        if let Some(tile) = self.tiles.remove(uid) {
            tile.viewer.stop();
        }
    }

    pub fn poll_frames(&mut self, ctx: &Context) -> bool {
        let mut changed = false;

        for (uid, tile) in &mut self.tiles {
            let mut last = None;
            let mut drained = 0;

            while let Ok(frame) = tile.viewer.frame_rx.try_recv() {
                last = Some(frame);
                drained += 1;
            }

            if let Some(frame) = last {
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
                    ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba),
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

    pub fn upsert_stream(&mut self, stream: &felrax_core::felrax_message::StreamAnnounce) {
        if stream.active {
            self.upsert_active_stream(stream);
        } else {
            self.pending_removal
                .entry(stream.stream_uid.clone())
                .or_insert_with(Instant::now);
        }
    }

    pub fn on_iroh_offer(&mut self, ticket_bytes: Vec<u8>, from_uid: &str, callsign: &str) {
        self.pending_removal.remove(from_uid);

        log::info!("IROH offer from={from_uid}");

        if let Some(existing) = self.tiles.remove(from_uid) {
            existing.viewer.stop();
            log::info!("IROH stopping old stream from {from_uid}");
        }

        self.callsigns
            .insert(from_uid.to_owned(), callsign.to_owned());

        self.open_iroh(ticket_bytes, from_uid);
    }

    pub fn tick_removals(&mut self) {
        let now = Instant::now();

        self.pending_removal.retain(|uid, since| {
            if now.duration_since(*since).as_secs() < 1 {
                return true;
            }

            if let Some(tile) = self.tiles.get(uid) {
                tile.viewer.stop();
            }

            self.streams.remove(uid);
            self.tiles.remove(uid);
            self.start_attempted.remove(uid);
            self.start_failed.remove(uid);

            log::info!("Stream {uid} deactivated removed");

            false
        });
    }

    pub fn show(&mut self, ui: &mut Ui, own_uid: &str) {
        if self.show_fullscreen(ui) {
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

        for stream in self.streams.values().cloned().collect::<Vec<_>>() {
            if stream.stream_uid == own_uid {
                continue;
            }

            self.show_stream_group(ui, &stream);
            ui.add_space(2.0);
        }
    }

    fn upsert_active_stream(&mut self, stream: &felrax_core::felrax_message::StreamAnnounce) {
        self.pending_removal.remove(&stream.stream_uid);

        use felrax_core::felrax_message::StreamTransport;

        let is_rtp = stream.transport == StreamTransport::RtpUdp as i32;

        let multicast_group = if stream.multicast_group.is_empty() {
            "239.1.1.100".to_owned()
        } else {
            stream.multicast_group.clone()
        };

        let rtp_port = if stream.rtp_port == 0 {
            5004
        } else {
            stream.rtp_port
        };

        let callsign = self
            .callsigns
            .get(&stream.stream_uid)
            .cloned()
            .unwrap_or_else(|| stream.stream_uid.clone());

        self.streams.insert(
            stream.stream_uid.clone(),
            StreamInfo {
                stream_uid: stream.stream_uid.clone(),
                is_rtp,
                multicast_group: multicast_group.clone(),
                rtp_port,
                callsign: callsign.clone(),
            },
        );

        if !is_rtp {
            return;
        }

        let receiver_dead = matches!(
            self.tiles
                .get(&stream.stream_uid)
                .map(|tile| tile.viewer.frame_rx.try_recv()),
            Some(Err(crossbeam_channel::TryRecvError::Disconnected))
        );

        if receiver_dead {
            log::info!(
                "RTP receiver for {} is dead, cleaning up for restart",
                stream.stream_uid
            );

            self.tiles.remove(&stream.stream_uid);
            self.start_attempted.remove(&stream.stream_uid);
        }

        if !self.tiles.contains_key(&stream.stream_uid)
            && !self.start_attempted.contains(&stream.stream_uid)
        {
            self.start_attempted.insert(stream.stream_uid.clone());

            self.open_rtp(&stream.stream_uid, &multicast_group, rtp_port as u16);
        }
    }

    fn show_fullscreen(&mut self, ui: &mut Ui) -> bool {
        let Some(uid) = self.fullscreen_uid.clone() else {
            return false;
        };

        let screen = ui.ctx().content_rect();
        let theme = UiTheme::tactical_dark();

        Area::new("fullscreen_stream".into())
            .fixed_pos(screen.min)
            .order(Order::Foreground)
            .show(ui.ctx(), |ui| {
                Frame::dark_canvas(ui.style()).show(ui, |ui| {
                    ui.set_min_size(screen.size());

                    if cfg!(any(target_os = "android", feature = "android-preview")) {
                        ui.add_space(32.0);
                    }

                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ComponentButtons::action_button(
                                ui,
                                theme,
                                "Close",
                                eframe::egui::Id::new("camera_fullscreen_close"),
                                ButtonVariant::Secondary,
                                ButtonContent::IconLeading(UiIcon::Close),
                                ButtonSize::Regular,
                                true,
                            ) {
                                self.fullscreen_uid = None;
                            }
                        });
                    });

                    self.show_fullscreen_texture(ui, &uid);
                });
            });

        true
    }

    fn show_fullscreen_texture(&self, ui: &mut Ui, uid: &str) {
        let Some(tile) = self.tiles.get(uid) else {
            return;
        };

        let Some(texture) = &tile.texture else {
            return;
        };

        ComponentMedia::texture(ui, texture, TextureFit::contain(ui.available_size()));
    }

    fn show_stream_group(&mut self, ui: &mut Ui, stream: &StreamInfo) {
        let theme = UiTheme::tactical_dark();
        let display_name = if stream.callsign != stream.stream_uid {
            format!("{} Stream", stream.callsign)
        } else {
            format!(
                "{} Stream",
                &stream.stream_uid[..stream.stream_uid.len().min(8)]
            )
        };

        ui.group(|ui| {
            ui.set_min_width(ui.available_width() - 16.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new(&display_name).strong());

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ComponentButtons::action_button(
                        ui,
                        theme,
                        "Fullscreen",
                        eframe::egui::Id::new(("camera_fullscreen", &stream.stream_uid)),
                        ButtonVariant::Secondary,
                        ButtonContent::Text,
                        ButtonSize::Compact,
                        true,
                    ) {
                        self.fullscreen_uid = Some(stream.stream_uid.clone());
                    }

                    let (label, color) = if stream.is_rtp {
                        ("Local", Color32::from_rgb(100, 200, 100))
                    } else {
                        ("Public", Color32::from_rgb(100, 150, 255))
                    };

                    ui.label(RichText::new(label).size(FMONO).color(color));
                });
            });

            if stream.is_rtp {
                self.show_rtp_stream(ui, stream);
            } else {
                self.show_iroh_stream(ui, stream);
            }
        });
    }

    fn show_rtp_stream(&mut self, ui: &mut Ui, stream: &StreamInfo) {
        let theme = UiTheme::tactical_dark();
        if let Some(tile) = self.tiles.get(&stream.stream_uid) {
            show_tile_texture(ui, tile, "active");
            return;
        }

        if let Some(error) = self.start_failed.get(&stream.stream_uid).cloned() {
            ui.label(
                RichText::new(format!("Err: {error}"))
                    .size(FMONO)
                    .color(Color32::from_rgb(220, 80, 80)),
            );

            if ComponentButtons::action_button(
                ui,
                theme,
                "Retry",
                eframe::egui::Id::new(("camera_retry", &stream.stream_uid)),
                ButtonVariant::Secondary,
                ButtonContent::IconLeading(UiIcon::Refresh),
                ButtonSize::Regular,
                true,
            ) {
                self.start_attempted.remove(&stream.stream_uid);
                self.start_failed.remove(&stream.stream_uid);

                self.open_rtp(
                    &stream.stream_uid,
                    &stream.multicast_group,
                    stream.rtp_port as u16,
                );
            }

            return;
        }

        if ComponentButtons::action_button(
            ui,
            theme,
            "Watch",
            eframe::egui::Id::new(("camera_watch", &stream.stream_uid)),
            ButtonVariant::Primary,
            ButtonContent::IconLeading(UiIcon::Eye),
            ButtonSize::Regular,
            true,
        ) {
            self.start_attempted.insert(stream.stream_uid.clone());

            self.open_rtp(
                &stream.stream_uid,
                &stream.multicast_group,
                stream.rtp_port as u16,
            );
        }
    }

    fn show_iroh_stream(&mut self, ui: &mut Ui, stream: &StreamInfo) {
        if let Some(tile) = self.tiles.get(&stream.stream_uid) {
            show_tile_texture(ui, tile, "active");
        } else {
            ui.label(
                RichText::new("Waiting for connection...")
                    .size(FMONO)
                    .color(Color32::GRAY),
            );
        }
    }
}

fn show_tile_texture(ui: &mut Ui, tile: &StreamTile, active_label: &str) {
    let duration = tile.start.elapsed();
    let frozen = tile.last_frame_time.elapsed().as_secs() > 5;

    if let Some(texture) = &tile.texture {
        ComponentMedia::texture_width(ui, texture, ui.available_width());

        let state = if frozen { "FREEZED" } else { active_label };

        let color = if frozen {
            Color32::from_rgb(220, 80, 80)
        } else {
            Color32::GRAY
        };

        ui.label(
            RichText::new(format!(
                "{} fr ({:.0} fps) {state} {}",
                tile.frame_count,
                tile.display_fps,
                format_duration(duration.as_secs()),
            ))
            .size(FMONO)
            .color(color),
        );
    } else {
        ui.label(RichText::new("Waiting...").size(FMONO).color(Color32::GRAY));
    }
}

fn format_duration(secs: u64) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;

    if hours > 0 {
        format!("{hours}h{minutes:02}m{seconds:02}s")
    } else if minutes > 0 {
        format!("{minutes}m{seconds:02}s")
    } else {
        format!("{seconds}s")
    }
}
