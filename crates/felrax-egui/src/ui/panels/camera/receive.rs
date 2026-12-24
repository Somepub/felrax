//! Receive handling for camera application panels.

use crate::ui::components::tokens::FMONO;
use crate::ui::components::{
    ActionButtonSpec, ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentMedia,
    TextureFit, UiIcon, UiTheme,
};
use eframe::egui::{
    Align, Area, Color32, ColorImage, Context, Frame, Layout, Order, RichText, TextureHandle,
    TextureOptions, Ui,
};
pub use felrax_core::camera::RgbaFrame;
use felrax_core::camera::{CameraStreamManager, StreamInfo, StreamViewStatus};
use felrax_core::profile::Identity;
use felrax_core::ui_profile;
use felrax_core::{group::GroupId, map::MapStateHandle};
use std::collections::HashMap;
use web_time::Instant;

const STREAM_TEXTURE_UPDATE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

struct StreamTile {
    generation: u64,
    texture: Option<TextureHandle>,
    frame_count: u64,
    start: Instant,
    last_frame_time: Instant,
    last_fps_time: Instant,
    last_fps_count: u64,
    display_fps: f64,
    last_texture_update: Instant,
    last_slow_upload_log: Option<Instant>,
}

impl StreamTile {
    fn new(generation: u64) -> Self {
        let now = Instant::now();
        Self {
            generation,
            texture: None,
            frame_count: 0,
            start: now,
            last_frame_time: now,
            last_fps_time: now,
            last_fps_count: 0,
            display_fps: 0.0,
            last_texture_update: now,
            last_slow_upload_log: None,
        }
    }
}

pub struct StreamPanel {
    sessions: CameraStreamManager,
    tiles: HashMap<String, StreamTile>,
    pub fullscreen_uid: Option<String>,
}

impl StreamPanel {
    pub fn new() -> Self {
        Self {
            sessions: CameraStreamManager::default(),
            tiles: HashMap::new(),
            fullscreen_uid: None,
        }
    }

    pub fn poll_frames(&mut self, ctx: &Context, display_frames: bool) -> bool {
        let mut changed = self.sessions.set_watching(display_frames);
        let updates = self.sessions.poll_frames();
        for update in updates {
            if !display_frames {
                continue;
            }
            let tile = self
                .tiles
                .entry(update.stream_uid.clone())
                .or_insert_with(|| StreamTile::new(update.generation));
            if tile.generation != update.generation {
                *tile = StreamTile::new(update.generation);
            }
            tile.frame_count += update.frames_received;
            tile.last_frame_time = Instant::now();
            let elapsed = tile.last_fps_time.elapsed().as_secs_f64();
            if elapsed >= 2.0 && tile.frame_count > tile.last_fps_count {
                tile.display_fps = (tile.frame_count - tile.last_fps_count) as f64 / elapsed;
                tile.last_fps_time = Instant::now();
                tile.last_fps_count = tile.frame_count;
            }
            if tile.texture.is_some()
                && tile.last_texture_update.elapsed() < STREAM_TEXTURE_UPDATE_INTERVAL
            {
                continue;
            }
            let upload_started = Instant::now();
            let image = ColorImage::from_rgba_unmultiplied(
                [update.frame.width, update.frame.height],
                &update.frame.rgba,
            );
            if let Some(texture) = tile.texture.as_mut() {
                texture.set(image, TextureOptions::LINEAR);
            } else {
                tile.texture = Some(ctx.load_texture(
                    format!("stream_{}", update.stream_uid),
                    image,
                    TextureOptions::LINEAR,
                ));
            }
            tile.last_texture_update = Instant::now();
            let upload_ms = upload_started.elapsed().as_millis();
            if upload_ms >= 16
                && tile
                    .last_slow_upload_log
                    .is_none_or(|last_log| last_log.elapsed().as_secs() >= 5)
            {
                log::warn!(
                    "Slow camera texture update uid={} size={}x{} elapsed_ms={}",
                    update.stream_uid,
                    update.frame.width,
                    update.frame.height,
                    upload_ms
                );
                tile.last_slow_upload_log = Some(Instant::now());
            }
            changed = true;
        }
        self.tiles.retain(|uid, tile| {
            self.sessions
                .viewer_generation(uid)
                .is_some_and(|generation| generation == tile.generation)
        });
        changed
    }

    pub fn streams_empty(&self) -> bool {
        self.sessions.streams_empty()
    }

    pub fn stream_count(&self) -> usize {
        self.sessions.stream_count()
    }

    pub fn has_active_viewers(&self) -> bool {
        self.sessions.has_active_viewers()
    }

    pub fn set_watching(&mut self, watching: bool) -> bool {
        self.sessions.set_watching(watching)
    }

    pub fn poll_network_events(
        &mut self,
        map_state: &MapStateHandle,
        identity: Identity,
        static_group_ids: &std::collections::HashSet<GroupId>,
    ) -> Option<bool> {
        self.sessions
            .poll_network_events(map_state, identity, static_group_ids)
    }

    pub fn tick_removals(&mut self) -> bool {
        self.sessions.tick_removals()
    }

    pub fn show(&mut self, ui: &mut Ui, own_uid: &str) {
        if self.show_fullscreen(ui) {
            return;
        }

        if self.sessions.streams_empty() {
            ui.label(
                RichText::new("No streams available.")
                    .small()
                    .color(Color32::GRAY),
            );

            return;
        }

        ui.label(
            RichText::new(format!(
                "Decoding up to {} incoming streams at once; choosing another replaces the oldest selection.",
                self.sessions.max_active_viewers()
            ))
            .small()
            .color(Color32::GRAY),
        );

        let mut streams = self.sessions.streams().cloned().collect::<Vec<_>>();
        streams.sort_by(|left, right| {
            left.callsign
                .to_lowercase()
                .cmp(&right.callsign.to_lowercase())
                .then_with(|| left.stream_uid.cmp(&right.stream_uid))
        });
        for stream in streams {
            if stream.stream_uid == own_uid {
                continue;
            }

            self.show_stream_group(ui, &stream);
            ui.add_space(2.0);
        }
    }

    fn show_fullscreen(&mut self, ui: &mut Ui) -> bool {
        let Some(uid) = self.fullscreen_uid.clone() else {
            return false;
        };

        let screen = ui.ctx().content_rect();
        let theme = UiTheme::tactical_dark();

        Area::new(eframe::egui::Id::unique("fullscreen_stream"))
            .fixed_pos(screen.min)
            .order(Order::Foreground)
            .show(ui.ctx(), |ui| {
                Frame::dark_canvas(ui.style()).show(ui, |ui| {
                    ui.set_min_size(screen.size());

                    if ui_profile::compact_ui() {
                        ui.add_space(32.0);
                    }

                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ComponentButtons::action_button(
                                ui,
                                ActionButtonSpec {
                                    theme,
                                    label: "Close",
                                    id: eframe::egui::Id::unique("camera_fullscreen_close"),
                                    variant: ButtonVariant::Secondary,
                                    content: ButtonContent::IconLeading(UiIcon::Close),
                                    size: ButtonSize::Regular,
                                    enabled: true,
                                },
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
            show_view_status(ui, self.sessions.view_status(uid), false);
            return;
        };

        let Some(texture) = &tile.texture else {
            show_view_status(ui, self.sessions.view_status(uid), false);
            return;
        };

        ComponentMedia::texture(ui, texture, TextureFit::contain(ui.available_size()));
        let status = self.sessions.view_status(uid);
        if status != StreamViewStatus::Live {
            show_view_status(ui, status, false);
        }
    }

    fn show_stream_group(&mut self, ui: &mut Ui, stream: &StreamInfo) {
        let theme = UiTheme::tactical_dark();
        let watched = self.sessions.is_watched(&stream.stream_uid);
        let display_name =
            if stream.callsign.trim().is_empty() || stream.callsign == stream.stream_uid {
                "Camera Stream".to_owned()
            } else {
                format!("{} Stream", stream.callsign)
            };

        ui.group(|ui| {
            ui.set_min_width(ui.available_width() - 16.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new(&display_name).strong());

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ComponentButtons::action_button(
                        ui,
                        ActionButtonSpec {
                            theme,
                            label: "Fullscreen",
                            id: eframe::egui::Id::unique(("camera_fullscreen", &stream.stream_uid)),
                            variant: ButtonVariant::Secondary,
                            content: ButtonContent::Text,
                            size: ButtonSize::Compact,
                            enabled: true,
                        },
                    ) {
                        self.sessions.set_watched(&stream.stream_uid, true);
                        self.fullscreen_uid = Some(stream.stream_uid.clone());
                    }

                    if ComponentButtons::action_button(
                        ui,
                        ActionButtonSpec {
                            theme,
                            label: if watched { "Stop" } else { "Watch" },
                            id: eframe::egui::Id::unique(("camera_watch", &stream.stream_uid)),
                            variant: if watched {
                                ButtonVariant::Danger
                            } else {
                                ButtonVariant::Primary
                            },
                            content: ButtonContent::Text,
                            size: ButtonSize::Compact,
                            enabled: true,
                        },
                    ) {
                        self.sessions.set_watched(&stream.stream_uid, !watched);
                    }

                    let (label, color) = if stream.is_rtp {
                        ("LAN · SRTP", Color32::from_rgb(100, 190, 150))
                    } else {
                        ("Iroh", Color32::from_rgb(100, 150, 255))
                    };

                    ui.label(RichText::new(label).size(FMONO).color(color));
                    ui.label(
                        RichText::new(stream.codec.label())
                            .size(FMONO)
                            .color(theme.text_muted),
                    );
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
        if let Some(tile) = self.tiles.get(&stream.stream_uid) {
            let error = self.sessions.decoder_error(&stream.stream_uid);
            show_tile_texture(ui, tile, "active", error.as_deref());
            let status = self.sessions.view_status(&stream.stream_uid);
            if error.is_none() && status != StreamViewStatus::Live {
                show_view_status(ui, status, true);
            }
        } else {
            show_view_status(ui, self.sessions.view_status(&stream.stream_uid), true);
        }
    }

    fn show_iroh_stream(&mut self, ui: &mut Ui, stream: &StreamInfo) {
        if let Some(tile) = self.tiles.get(&stream.stream_uid) {
            let error = self.sessions.decoder_error(&stream.stream_uid);
            show_tile_texture(ui, tile, "active", error.as_deref());
            let status = self.sessions.view_status(&stream.stream_uid);
            if error.is_none() && status != StreamViewStatus::Live {
                show_view_status(ui, status, false);
            }
        } else {
            show_view_status(ui, self.sessions.view_status(&stream.stream_uid), false);
        }
    }
}

fn show_view_status(ui: &mut Ui, status: StreamViewStatus, is_rtp: bool) {
    let (text, color) = match status {
        StreamViewStatus::NotWatching => (
            "Not watching. Select Watch to start this stream.".to_owned(),
            Color32::GRAY,
        ),
        StreamViewStatus::WaitingForOffer => (
            if is_rtp {
                "Waiting for the encrypted stream key...".to_owned()
            } else {
                "Waiting for the sender's connection offer...".to_owned()
            },
            Color32::GRAY,
        ),
        StreamViewStatus::Connecting => ("Connecting to sender...".to_owned(), Color32::LIGHT_BLUE),
        StreamViewStatus::Connected => (
            "Connected; waiting for video data...".to_owned(),
            Color32::LIGHT_BLUE,
        ),
        StreamViewStatus::WaitingForKeyframe => (
            "Receiving connection; waiting for a keyframe...".to_owned(),
            Color32::LIGHT_BLUE,
        ),
        StreamViewStatus::Receiving => (
            "Receiving video; waiting for the first decoded frame...".to_owned(),
            Color32::LIGHT_BLUE,
        ),
        StreamViewStatus::Live => ("Live".to_owned(), Color32::LIGHT_GREEN),
        StreamViewStatus::Stalled => (
            "No video frames recently; checking the connection...".to_owned(),
            Color32::YELLOW,
        ),
        StreamViewStatus::Retrying(error) => (format!("Reconnecting: {error}"), Color32::YELLOW),
        StreamViewStatus::Failed(error) => (format!("Stream failed: {error}"), Color32::LIGHT_RED),
    };
    ui.label(RichText::new(text).size(FMONO).color(color));
}

fn show_tile_texture(ui: &mut Ui, tile: &StreamTile, active_label: &str, error: Option<&str>) {
    let duration = tile.start.elapsed();
    let frozen = tile.last_frame_time.elapsed().as_secs() > 5;

    if let Some(texture) = &tile.texture {
        ComponentMedia::texture_width(ui, texture, ui.available_width());
        let state = if frozen { "FROZEN" } else { active_label };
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
    }
    if let Some(error) = error {
        ui.label(
            RichText::new(error)
                .size(FMONO)
                .color(Color32::from_rgb(230, 110, 100)),
        );
    } else if tile.texture.is_none() {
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
