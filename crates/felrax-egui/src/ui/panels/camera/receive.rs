//! Receive handling for camera application panels.

use crate::ui::components::ActionButtonSpec;
use crate::ui::components::tokens::*;
use eframe::egui::{
    Align, Area, Color32, ColorImage, Context, Frame, Layout, Order, RichText, TextureHandle,
    TextureOptions, Ui,
};
pub use felrax_core::camera::RgbaFrame;
use felrax_core::camera::{CameraStreamManager, StreamInfo};
use felrax_core::profile::Identity;
use felrax_core::ui_profile;
use felrax_core::{group::GroupId, map::MapStateHandle};
use std::collections::HashMap;
use web_time::Instant;

use crate::ui::components::{
    ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentMedia, TextureFit, UiIcon,
    UiTheme,
};

struct StreamTile {
    generation: u64,
    texture: Option<TextureHandle>,
    frame_count: u64,
    start: Instant,
    last_frame_time: Instant,
    last_fps_time: Instant,
    last_fps_count: u64,
    display_fps: f64,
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
        let mut changed = false;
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

        for stream in self.sessions.streams().cloned().collect::<Vec<_>>() {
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
            return;
        };

        let Some(texture) = &tile.texture else {
            return;
        };

        ComponentMedia::texture(ui, texture, TextureFit::contain(ui.available_size()));
    }

    fn show_stream_group(&mut self, ui: &mut Ui, stream: &StreamInfo) {
        let theme = UiTheme::tactical_dark();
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
                        self.fullscreen_uid = Some(stream.stream_uid.clone());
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
        } else {
            ui.label(
                RichText::new("Waiting for encrypted stream key...")
                    .size(FMONO)
                    .color(Color32::GRAY),
            );
        }
    }

    fn show_iroh_stream(&mut self, ui: &mut Ui, stream: &StreamInfo) {
        if let Some(tile) = self.tiles.get(&stream.stream_uid) {
            let error = self.sessions.decoder_error(&stream.stream_uid);
            show_tile_texture(ui, tile, "active", error.as_deref());
        } else {
            ui.label(
                RichText::new("Waiting for connection...")
                    .size(FMONO)
                    .color(Color32::GRAY),
            );
        }
    }
}

fn show_tile_texture(ui: &mut Ui, tile: &StreamTile, active_label: &str, error: Option<&str>) {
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
