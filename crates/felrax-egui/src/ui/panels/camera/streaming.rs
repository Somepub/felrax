use super::{BitratePreset, CameraPanel, QualityPreset, RouteMode};
use crate::ui::components::{
    ComponentInputs, ComponentLayout, ComponentSelection, InputWidth, SectionHeader, UiIcon,
    UiTheme,
    tokens::{FS, S4, S6, S10, S12, S14},
};
use eframe::egui::{Checkbox, RichText, Ui};
use felrax_core::{
    camera::{VideoCodec, get_max_fps},
    felrax_message::StreamTransport,
    group::{Group, GroupProtocol},
};
use std::collections::HashSet;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use eframe::egui::Color32;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use felrax_core::camera::desktop::capture_error;

#[cfg(not(target_arch = "wasm32"))]
use felrax_core::map::CameraInput;

#[cfg(target_os = "android")]
use crate::ui::components::Segment;

#[cfg(target_os = "android")]
use felrax_core::camera::android::configure_camera;

impl CameraPanel {
    pub(super) fn stream_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        #[cfg(target_arch = "wasm32")]
        {
            ComponentLayout::card(ui, theme, |ui| {
                ComponentLayout::section_header(
                    ui,
                    theme,
                    SectionHeader {
                        icon: UiIcon::Camera,
                        title: "STREAM",
                    },
                );
                ui.add_space(S10);
                ui.label(
                    RichText::new("Live camera streaming is unavailable in the web app.")
                        .color(theme.text_muted),
                );
            });
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        ComponentLayout::card(ui, theme, |ui| {
            ComponentLayout::section_header(
                ui,
                theme,
                SectionHeader {
                    icon: UiIcon::Camera,
                    title: "STREAM",
                },
            );

            ui.add_space(S12);

            ComponentLayout::section_title(ui, theme, "Transport");
            ui.add_space(S6);
            if self.streaming {
                let active = match self.active_transport {
                    StreamTransport::Iroh => "Iroh",
                    StreamTransport::RtpUdp => "RTP · LAN",
                };
                ui.label(RichText::new(active).color(theme.text));
            } else {
                ComponentSelection::segmented_control(
                    ui,
                    theme,
                    "camera_route_mode",
                    &mut self.route_mode,
                    &RouteMode::SEGMENTS,
                );
            }
            if self.route_mode == RouteMode::RtpLan {
                ui.label(
                    RichText::new(
                        "Local Wi-Fi multicast, protected with SRTP. Uses encrypted Felrax groups.",
                    )
                    .small()
                    .color(theme.text_muted),
                );
            } else {
                ui.label(
                    RichText::new(
                        "Iroh connects viewers over the internet or a direct network path.",
                    )
                    .small()
                    .color(theme.text_muted),
                );
            }

            ui.add_space(S12);
            ComponentLayout::section_title(ui, theme, "Video codec");
            ui.add_space(S4);
            if self.streaming {
                ui.label(RichText::new(self.active_codec.label()).color(theme.text));
            } else {
                ComponentInputs::combo(
                    ui,
                    "camera_video_codec",
                    self.codec.label(),
                    InputWidth::Exact(180.0),
                    theme,
                    |ui| {
                        if VideoCodec::Av1.is_enabled() {
                            ui.selectable_value(&mut self.codec, VideoCodec::Av1, "AV1");
                        }
                        if VideoCodec::H264.is_enabled() {
                            ui.selectable_value(&mut self.codec, VideoCodec::H264, "H.264");
                        }
                        if VideoCodec::Vp8.is_enabled() {
                            ui.selectable_value(&mut self.codec, VideoCodec::Vp8, "VP8");
                        }
                    },
                );
            }
            ui.label(
                RichText::new("The selected codec must be supported by both devices.")
                    .small()
                    .color(theme.text_muted),
            );

            ui.add_space(S12);
            self.group_selection(ui, theme);

            ui.add_space(S14);

            ComponentLayout::section_title(ui, theme, "FPS");
            ui.add_space(S4);

            ComponentInputs::slider_value_row(ui, theme, &mut self.fps, 5..=self.max_fps, 5, "");

            ui.add_space(S10);

            ComponentLayout::section_title(ui, theme, "Resolution");
            ui.add_space(S4);

            ComponentInputs::slider_value_row(ui, theme, &mut self.width, 320..=1920, 160, "px");

            ComponentInputs::slider_value_row(ui, theme, &mut self.height, 240..=1080, 120, "px");

            ui.add_space(S10);

            ComponentLayout::section_title(ui, theme, "Bitrate");
            ui.add_space(S4);

            ComponentInputs::combo(
                ui,
                "camera_bitrate",
                self.bitrate.label(),
                InputWidth::Exact(180.0),
                theme,
                |ui| {
                    for preset in BitratePreset::ALL {
                        ui.selectable_value(&mut self.bitrate, preset, preset.label());
                    }
                },
            );

            ui.add_space(S12);

            ComponentLayout::section_title(ui, theme, "Quality");
            ui.add_space(S4);

            ComponentInputs::combo(
                ui,
                "camera_quality",
                self.quality.label(),
                InputWidth::Exact(180.0),
                theme,
                |ui| {
                    for preset in QualityPreset::ALL {
                        ui.selectable_value(&mut self.quality, preset, preset.label());
                    }
                },
            );

            ui.add_space(S12);

            ComponentLayout::section_title(ui, theme, "Camera");
            ui.add_space(S4);

            self.camera_source_controls(ui, theme);
        });

        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
        if let Some(error) = capture_error() {
            ui.add_space(S6);
            ui.label(RichText::new(error).size(11.0).color(Color32::LIGHT_RED));
        }

        #[cfg(not(target_arch = "wasm32"))]
        if self.streaming {
            self.preview_section(ui, theme);
        }
    }

    fn group_selection(&mut self, ui: &mut Ui, theme: UiTheme) {
        ComponentLayout::section_title(ui, theme, "Send to channels");
        ui.add_space(S4);

        let mut groups = {
            let profile = self.profile_store.profile();
            let profile = profile.read();
            profile.groups.entries.values().cloned().collect::<Vec<_>>()
        };
        groups.sort_by_key(|a| a.name.to_lowercase());

        let valid = groups
            .iter()
            .filter(|group| {
                camera_group_available(group)
                    && (self.route_mode != RouteMode::RtpLan
                        || group.protocol == GroupProtocol::StaticGroupKey)
            })
            .map(|group| group.id)
            .collect::<HashSet<_>>();
        if !self.streaming {
            self.selected_groups.retain(|id| valid.contains(id));
        }

        if groups.is_empty() {
            ui.label(
                RichText::new("No secure channels. Create one in Groups first.")
                    .size(FS)
                    .color(theme.text_muted),
            );
            return;
        }

        for group in groups {
            let rtp_group_ok = self.route_mode != RouteMode::RtpLan
                || group.protocol == GroupProtocol::StaticGroupKey;
            let available = camera_group_available(&group) && rtp_group_ok;
            let selected = self.selected_groups.contains(&group.id);
            let enabled = available && !self.streaming;
            let mut checked = selected;
            let response = ui.add_enabled(enabled, Checkbox::new(&mut checked, &group.name));

            if enabled && checked != selected {
                if checked {
                    self.selected_groups.insert(group.id);
                } else {
                    self.selected_groups.remove(&group.id);
                }
            }
            if !available {
                response.on_hover_text(if !group.enabled {
                    "This channel is disabled"
                } else if !rtp_group_ok {
                    "RTP LAN streaming requires an encrypted shared-key group"
                } else {
                    "This group has no encryption credentials"
                });
            }
        }
    }

    fn camera_source_controls(&mut self, ui: &mut Ui, theme: UiTheme) {
        #[cfg(target_os = "android")]
        {
            ComponentSelection::segmented_control(
                ui,
                theme,
                "camera_facing",
                &mut self.front,
                &[
                    Segment {
                        value: false,
                        icon: UiIcon::Camera,
                        label: "Back",
                    },
                    Segment {
                        value: true,
                        icon: UiIcon::Camera,
                        label: "Front",
                    },
                ],
            );
        }

        #[cfg(not(target_os = "android"))]
        {
            if self.device_list.is_empty() {
                ui.label(
                    RichText::new("No webcam found")
                        .size(FS)
                        .color(theme.text_muted),
                );

                return;
            }

            let current = self
                .device_list
                .get(self.device)
                .cloned()
                .unwrap_or_default();

            ComponentInputs::combo(
                ui,
                "camera_device",
                &current,
                InputWidth::Exact(220.0),
                theme,
                |ui| {
                    for (index, name) in self.device_list.iter().enumerate() {
                        ui.selectable_value(&mut self.device, index, name);
                    }
                },
            );
        }
    }

    pub(super) fn start_streaming(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.codec.is_enabled() {
                log::error!(
                    "Cannot start camera stream: {} is disabled in this build",
                    self.codec.label()
                );
                return;
            }
            if self.selected_groups.is_empty() {
                return;
            }
            self.active_transport = self.route_mode.transport();
            self.active_codec = self.codec;
            self.streaming = true;

            if self.preview_open {
                self.preview_retry_after = None;
                self.preview_retry_attempts = 0;
                self.start_preview_decoder();
            }

            self.dispatcher
                .dispatch_camera(CameraInput::StartStreaming {
                    groups: self.selected_groups.iter().copied().collect(),
                    transport: self.active_transport,
                    codec: self.active_codec,
                    width: self.width as u32,
                    height: self.height as u32,
                    fps: self.fps as u32,
                    bitrate: self.bitrate.value() as u32,
                    iframe: self.quality.iframe() as u32,
                    front: self.front,

                    #[cfg(not(target_os = "android"))]
                    camera_device: self.device,
                });
        }
    }

    pub(super) fn stop_streaming(&mut self) {
        self.streaming = false;
        self.stop_preview_decoder();

        #[cfg(not(target_arch = "wasm32"))]
        self.dispatcher.dispatch_camera(CameraInput::StopStreaming {
            transport: self.active_transport,
            codec: self.active_codec,
        });
    }

    #[cfg(target_os = "android")]
    pub(super) fn device_uid(&self) -> String {
        self.profile_store.profile().read().identity.uid.clone()
    }

    pub(super) fn push_camera_settings(&self) {
        #[cfg(target_os = "android")]
        configure_camera(
            self.fps,
            self.bitrate.value(),
            self.width,
            self.height,
            self.front,
            self.quality.iframe(),
            self.codec as i32,
        );
    }

    pub(super) fn clamp_fps(&mut self) {
        self.max_fps = get_max_fps();

        if self.fps > self.max_fps {
            self.fps = self.max_fps;
        }
    }
}

fn camera_group_available(group: &Group) -> bool {
    group.enabled
}
