use eframe::egui::{
    Align2, Color32, ColorImage, Context, FontId, Id, Rect, RichText, Sense, Slider, Stroke,
    TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::components::camera::receive::RgbaFrame;
use crate::components::ui_kit::{
    UiIcon, UiTheme, card, phosphor_icon, section_header, section_title, styled_combo,
};
use felrax_core::{
    dispatcher::DispatcherHandle, felrax_message::StreamTransport, map::controller::CameraInput,
    profile::ProfileStoreHandle,
};

pub mod receive;
pub use receive::StreamPanel;

use super::ui_kit::PanelShell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CameraTab {
    Stream,
    Watch,
}

pub struct CameraFeedPanel {
    pub receive: StreamPanel,
    dispatcher: DispatcherHandle,
    profile_store: ProfileStoreHandle,
    menu_state: crate::components::UiStateHandle,
    fps: i32,
    bitrate: i32,
    width: i32,
    height: i32,
    front: bool,
    iframe: i32,
    max_fps: i32,
    tab: CameraTab,
    route_mode: u8,
    streaming: bool,
    preview_open: bool,
    preview_frames: Option<crossbeam_channel::Receiver<RgbaFrame>>,
    preview_stop: Option<Arc<AtomicBool>>,
    preview_texture: Option<TextureHandle>,

    #[cfg(not(target_os = "android"))]
    device: usize,
    #[cfg(not(target_os = "android"))]
    device_list: Vec<String>,
}

impl CameraFeedPanel {
    pub fn new(
        dispatcher: DispatcherHandle,
        profile_store: ProfileStoreHandle,
        menu_state: crate::components::UiStateHandle,
    ) -> Self {
        Self {
            receive: StreamPanel::new(),
            dispatcher,
            profile_store,
            menu_state,
            fps: 30,
            bitrate: 4_000_000,
            width: 640,
            height: 480,
            front: false,
            iframe: 1,
            max_fps: felrax_core::camera::get_max_fps(),
            #[cfg(not(target_os = "android"))]
            device: 0,
            #[cfg(not(target_os = "android"))]
            device_list: Vec::new(),
            tab: CameraTab::Stream,
            route_mode: 1,
            streaming: false,
            preview_open: true,
            preview_frames: None,
            preview_stop: None,
            preview_texture: None,
        }
    }

    pub fn poll_preview(&mut self, ctx: &Context) -> bool {
        let mut changed = false;

        if let Some(ref frames) = self.preview_frames {
            let mut last = None;

            while let Ok(frame) = frames.try_recv() {
                last = Some(frame);
            }

            if let Some(frame) = last {
                self.preview_texture = Some(ctx.load_texture(
                    "preview_stream",
                    ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba),
                    TextureOptions::LINEAR,
                ));

                changed = true;
            }
        }

        changed
    }

    fn device_uid(&self) -> String {
        self.profile_store.profile().read().identity.uid.clone()
    }

    fn start_preview_decoder(&mut self) {
        if let Some(ref stop) = self.preview_stop {
            stop.store(false, std::sync::atomic::Ordering::SeqCst);
        }

        let duid = self.device_uid();
        let nal_rx = felrax_core::camera::start_preview();
        let (frame_tx, frame_rx) = crossbeam_channel::bounded::<RgbaFrame>(60);
        let stop = Arc::new(AtomicBool::new(true));
        let uid = format!("preview-{duid}");
        let thread_stop = stop.clone();

        std::thread::spawn(move || {
            crate::components::camera::receive::decode_loop_software(
                nal_rx,
                frame_tx,
                &uid,
                thread_stop,
            );
        });

        self.preview_frames = Some(frame_rx);
        self.preview_stop = Some(stop);
    }

    fn stop_preview_decoder(&mut self) {
        if let Some(ref stop) = self.preview_stop {
            stop.store(false, std::sync::atomic::Ordering::SeqCst);
        }

        self.preview_frames = None;
        self.preview_stop = None;
        self.preview_texture = None;

        felrax_core::camera::stop_preview();
    }

    fn push_camera_settings(&self) {
        #[cfg(target_os = "android")]
        felrax_core::camera::android::configure_camera(
            self.fps,
            self.bitrate,
            self.width,
            self.height,
            self.front,
            self.iframe,
        );
    }

    fn transport(&self, rm: u8) -> StreamTransport {
        if rm == 0 {
            StreamTransport::RtpUdp
        } else {
            StreamTransport::Webrtc
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().show_camera_feed {
            return;
        }

        self.push_camera_settings();
        self.max_fps = felrax_core::camera::get_max_fps();
        if self.fps > self.max_fps {
            self.fps = self.max_fps;
        }

        let response = PanelShell::new("camera_feed_panel")
            .title("Camera Feed")
            .subtitle(match self.tab {
                CameraTab::Stream => "Broadcast your camera",
                CameraTab::Watch => "Watch incoming streams",
            })
            .icon(UiIcon::Camera)
            .width(572.0)
            .right_margin(28)
            .show(ui, |ui, theme| {
                self.show_body(ui, theme);
            });

        if response.close_clicked {
            self.menu_state.write().show_camera_feed = false;
        }
    }

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        segmented_camera_toggle(ui, theme, &mut self.tab);

        ui.add_space(14.0);

        match self.tab {
            CameraTab::Stream => self.stream_body(ui, theme),
            CameraTab::Watch => {
                let own_uid = self.profile_store.profile().read().identity.uid.clone();
                self.receive.show(ui, &own_uid);
            }
        }
    }

    fn stream_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        card(ui, theme, |ui| {
            section_header(ui, theme, UiIcon::Camera, "STREAM");

            ui.add_space(12.0);

            section_title(ui, theme, "Mode");
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                if self.mode_chip(ui, theme, "Public", self.route_mode == 1) {
                    self.route_mode = 1;
                }
                if self.mode_chip(ui, theme, "Local", self.route_mode == 0) {
                    self.route_mode = 0;
                }
            });

            ui.add_space(14.0);

            section_title(ui, theme, "FPS");
            ui.add_space(4.0);
            let mut fps_val = self.fps;
            self.slider_row(ui, theme, "fps", &mut fps_val, 5..=self.max_fps, 5, "");
            self.fps = fps_val;

            ui.add_space(10.0);

            section_title(ui, theme, "Resolution");
            ui.add_space(4.0);
            let mut w_val = self.width;
            self.slider_row(ui, theme, "width", &mut w_val, 320..=1920, 160, "px");
            self.width = w_val;
            let mut h_val = self.height;
            self.slider_row(ui, theme, "height", &mut h_val, 240..=1080, 120, "px");
            self.height = h_val;

            ui.add_space(10.0);

            section_title(ui, theme, "Bitrate");
            ui.add_space(4.0);

            let bitrate_label = match self.bitrate {
                1_000_000 => "Low",
                2_500_000 => "Medium",
                4_000_000 => "High",
                8_000_000 => "Ultra",
                _ => "High",
            };

            styled_combo(ui, "cam_bitrate", bitrate_label, 180.0, theme, |ui| {
                for (val, label) in [
                    (1_000_000, "Low"),
                    (2_500_000, "Medium"),
                    (4_000_000, "High"),
                    (8_000_000, "Ultra"),
                ] {
                    ui.selectable_value(&mut self.bitrate, val, label);
                }
            });

            ui.add_space(12.0);

            section_title(ui, theme, "Quality");
            ui.add_space(4.0);

            let quality_label = match self.iframe {
                1 => "Speed",
                2 => "Balanced",
                5 => "Smaller",
                _ => "Balanced",
            };

            styled_combo(ui, "cam_quality", quality_label, 180.0, theme, |ui| {
                for (val, label) in [(1, "Speed"), (2, "Balanced"), (5, "Smaller")] {
                    ui.selectable_value(&mut self.iframe, val, label);
                }
            });

            ui.add_space(12.0);

            section_title(ui, theme, "Camera");
            ui.add_space(4.0);

            #[cfg(target_os = "android")]
            {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.front, false, "Back");
                    ui.selectable_value(&mut self.front, true, "Front");
                });
            }

            #[cfg(not(target_os = "android"))]
            {
                if self.device_list.is_empty() {
                    self.device_list = felrax_core::camera::desktop::list_cameras();
                }

                if self.device_list.is_empty() {
                    ui.label(
                        RichText::new("No webcam found")
                            .size(12.0)
                            .color(theme.text_muted),
                    );
                } else {
                    let current = self
                        .device_list
                        .get(self.device)
                        .cloned()
                        .unwrap_or_default();

                    styled_combo(ui, "cam_device", &current, 220.0, theme, |ui| {
                        for (i, name) in self.device_list.iter().enumerate() {
                            ui.selectable_value(&mut self.device, i, name);
                        }
                    });
                }
            }
        });

        ui.add_space(14.0);

        let (btn_label, btn_color) = if self.streaming {
            ("Stop Streaming", Color32::from_rgb(200, 60, 60))
        } else {
            ("Start Streaming", Color32::from_rgb(60, 160, 60))
        };

        let btn_rect = eframe::egui::Rect::from_min_size(
            eframe::egui::pos2(ui.cursor().min.x, ui.cursor().min.y),
            vec2(ui.available_width(), 38.0),
        );

        let clicked = self.custom_button(ui, btn_rect, btn_label, btn_color);

        if clicked {
            self.streaming = !self.streaming;

            if self.streaming {
                if self.preview_open {
                    self.start_preview_decoder();
                }
                self.dispatcher
                    .dispatch_camera(CameraInput::StartStreaming {
                        transport: self.transport(self.route_mode),
                        width: self.width as u32,
                        height: self.height as u32,
                        fps: self.fps as u32,
                        bitrate: self.bitrate as u32,
                        iframe: self.iframe as u32,
                        front: self.front,
                        #[cfg(not(target_os = "android"))]
                        camera_device: self.device,
                    });
            } else {
                self.stop_preview_decoder();
                self.dispatcher.dispatch_camera(CameraInput::StopStreaming {
                    transport: self.transport(self.route_mode),
                });
            }
        }

        if self.streaming {
            ui.add_space(10.0);

            let arrow = if self.preview_open { "▾" } else { "▸" };

            if ui
                .selectable_label(self.preview_open, format!("{arrow} Preview"))
                .clicked()
            {
                self.preview_open = !self.preview_open;

                if self.preview_open {
                    self.start_preview_decoder();
                } else {
                    self.stop_preview_decoder();
                }
            }

            if self.preview_open {
                ui.add_space(6.0);

                if let Some(ref texture) = self.preview_texture {
                    let size = texture.size_vec2();
                    let aspect = if size.y > 0.0 { size.x / size.y } else { 1.6 };
                    let preview_w = ui.available_width();

                    ui.image(eframe::egui::load::SizedTexture {
                        id: texture.id(),
                        size: vec2(preview_w, preview_w / aspect),
                    });

                    ui.ctx().request_repaint();
                } else if self.preview_frames.is_some() {
                    ui.label(
                        RichText::new("Waiting for frames...")
                            .size(11.0)
                            .color(theme.text_muted),
                    );
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    fn slider_row(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        id: &str,
        value: &mut i32,
        range: std::ops::RangeInclusive<i32>,
        step: i32,
        suffix: &str,
    ) {
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);

            let slider_w = ui.available_width() - 58.0;

            let mut v = *value;
            let resp = ui.add_sized(
                [slider_w, 20.0],
                Slider::new(&mut v, range).step_by(step as f64),
            );

            if resp.changed() {
                *value = v;
            }

            let bg = theme.input;
            let val_rect = eframe::egui::Rect::from_min_size(
                eframe::egui::pos2(ui.cursor().min.x + 4.0, ui.cursor().min.y),
                vec2(46.0, 22.0),
            );

            ui.painter().rect_filled(val_rect, 5.0, bg);
            ui.painter().text(
                val_rect.center(),
                Align2::CENTER_CENTER,
                format!("{value}{suffix}"),
                FontId::proportional(11.0),
                theme.text,
            );

            ui.allocate_exact_size(vec2(54.0, 22.0), eframe::egui::Sense::hover());
        });
    }

    fn mode_chip(&self, ui: &mut Ui, theme: UiTheme, label: &str, active: bool) -> bool {
        let (rect, resp) = ui.allocate_exact_size(vec2(90.0, 30.0), eframe::egui::Sense::click());

        let fill = if active {
            theme.primary
        } else if resp.hovered() {
            theme.secondary_hover
        } else {
            theme.secondary
        };

        let text_color = if active {
            theme.primary_text
        } else {
            theme.text
        };

        let stroke = if active {
            eframe::egui::Stroke::new(1.0, theme.primary)
        } else {
            eframe::egui::Stroke::new(1.0, theme.border)
        };

        ui.painter().rect_filled(rect, 6.0, fill);
        ui.painter()
            .rect_stroke(rect, 6.0, stroke, eframe::egui::StrokeKind::Inside);

        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(13.0),
            text_color,
        );

        resp.clicked()
    }

    fn custom_button(
        &self,
        ui: &mut Ui,
        rect: eframe::egui::Rect,
        label: &str,
        color: Color32,
    ) -> bool {
        let resp = ui.interact(
            rect,
            Id::new(("cam_btn", label)),
            eframe::egui::Sense::click(),
        );

        let fill = if resp.hovered() {
            let mut c = color;
            c = Color32::from_rgb(
                (c.r() as f32 * 0.85) as u8,
                (c.g() as f32 * 0.85) as u8,
                (c.b() as f32 * 0.85) as u8,
            );
            c
        } else {
            color
        };

        ui.painter().rect_filled(rect, 8.0, fill);

        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(14.0),
            Color32::WHITE,
        );

        resp.clicked()
    }
}

fn segmented_camera_toggle(ui: &mut Ui, theme: UiTheme, tab: &mut CameraTab) {
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());

    ui.painter().rect_filled(outer, 9.0, theme.input);
    ui.painter().rect_stroke(
        outer,
        9.0,
        Stroke::new(1.0, theme.border),
        eframe::egui::StrokeKind::Inside,
    );

    let inner = outer.shrink(4.0);
    let gap = 4.0;
    let w = (inner.width() - gap) / 2.0;

    let stream_rect = Rect::from_min_size(inner.min, vec2(w, inner.height()));
    let watch_rect = Rect::from_min_size(
        pos2(stream_rect.right() + gap, inner.top()),
        vec2(w, inner.height()),
    );

    if camera_segment_button(
        ui,
        theme,
        stream_rect,
        UiIcon::Camera,
        "Stream",
        *tab == CameraTab::Stream,
        Id::new("camera_tab_stream"),
    ) {
        *tab = CameraTab::Stream;
    }

    if camera_segment_button(
        ui,
        theme,
        watch_rect,
        UiIcon::Radio,
        "Watch",
        *tab == CameraTab::Watch,
        Id::new("camera_tab_watch"),
    ) {
        *tab = CameraTab::Watch;
    }
}

fn camera_segment_button(
    ui: &mut Ui,
    theme: UiTheme,
    rect: Rect,
    icon: UiIcon,
    label: &str,
    active: bool,
    id: Id,
) -> bool {
    let response = ui.interact(rect, id, Sense::click());

    let fill = if active {
        theme.primary
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        Color32::TRANSPARENT
    };

    let text = if active {
        theme.primary_text
    } else {
        theme.text_muted
    };

    ui.painter().rect_filled(rect, 7.0, fill);

    let text_pos = pos2(rect.center().x - 12.0, rect.center().y);
    let icon_pos = pos2(text_pos.x - 22.0, rect.center().y);

    phosphor_icon(ui, icon_pos, icon, text, 14.0);

    ui.painter().text(
        text_pos,
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        text,
    );

    response.clicked()
}
