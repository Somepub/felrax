use eframe::egui::{
    Align, Button, Color32, ColorImage, ComboBox, Context, Frame, Id, Layout, RichText, Slider,
    TextureHandle, TextureOptions, Ui, Vec2, Window, vec2,
};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crate::components::camera::receive::RgbaFrame;
use felrax_core::felrax_message::StreamTransport;

pub mod receive;
pub use receive::StreamPanel;

pub struct CameraFeedPanel {
    pub receive: StreamPanel,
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
    mode: u8,
    preview_open: bool,
    preview_frames: Option<crossbeam_channel::Receiver<RgbaFrame>>,
    preview_stop: Option<Arc<AtomicBool>>,
    preview_texture: Option<TextureHandle>,
    last_announce: Option<Instant>,
}

impl CameraFeedPanel {
    pub fn new() -> Self {
        Self {
            receive: StreamPanel::new(),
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
            preview_open: true,
            preview_frames: None,
            preview_stop: None,
            preview_texture: None,
            last_announce: None,
        }
    }

    pub fn poll_preview(&mut self, ctx: &Context) -> bool {
        let mut changed = false;
        if let Some(ref fr) = self.preview_frames {
            let mut last: Option<RgbaFrame> = None;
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

    fn start_preview_decoder(&mut self, duid: &str) {
        if let Some(ref stop) = self.preview_stop {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let nal_rx = felrax_core::camera::start_preview();
        let (frame_tx, frame_rx) = crossbeam_channel::bounded::<RgbaFrame>(60);
        let stop = Arc::new(AtomicBool::new(false));
        let uid = format!("preview-{duid}");
        let st = stop.clone();
        std::thread::spawn(move || {
            crate::components::camera::receive::decode_loop_software(nal_rx, frame_tx, &uid, st);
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

    fn push_camera_settings(&self) {
        #[cfg(target_os = "android")]
        felrax_core::camera::android::configure_camera(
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
                    self.camera_device_list = felrax_core::camera::desktop::list_cameras();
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
                            ui.label("Mode:");
                        }
                        ui.horizontal(|ui| {
                            if !narrow {
                                ui.label("Mode:");
                            }
                            ui.selectable_value(rm, 1, "Public");
                            ui.selectable_value(rm, 0, "Local");
                        });
                        self.show_stream_settings(ui);
                        ui.add_space(4.0);

                        let btn_h = if is_mobile { 34.0 } else { 22.0 };
                        let (txt, clr) = if *cs {
                            (
                                "Stop Streaming",
                                Color32::from_rgb(200, 60, 60),
                            )
                        } else {
                            (
                                "Start Streaming",
                                Color32::from_rgb(60, 160, 60),
                            )
                        };
                        if ui
                            .with_layout(Layout::top_down(Align::Center), |ui| {
                                ui.add(
                                    Button::new(
                                        RichText::new(txt).color(Color32::WHITE),
                                    )
                                    .fill(clr)
                                    .min_size(Vec2::new(200.0, btn_h)),
                                )
                            })
                            .inner
                            .clicked()
                        {
                            *cs = !*cs;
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
                                    StreamTransport::RtpUdp
                                } else {
                                    StreamTransport::Webrtc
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
                                    felrax_core::camera::desktop::start_capture(
                                        self.camera_device,
                                        self.camera_width as u32,
                                        self.camera_height as u32,
                                        self.camera_fps as u32,
                                    );
                                } else {
                                    felrax_core::camera::desktop::stop_capture();
                                }
                                let transport = if *rm == 0 {
                                    StreamTransport::RtpUdp
                                } else {
                                    StreamTransport::Webrtc
                                };
                                if let Some(b) = pb {
                                    felrax_core::camera::announce_stream(
                                        b, duid, "", 0, transport, *cs,
                                    );
                                }
                            }
                        }
                        if *cs && pb.is_some() {
                            let now = Instant::now();
                            let reannounce = match self.last_announce {
                                Some(t) => now.duration_since(t).as_secs() >= 5,
                                None => true,
                            };
                            if reannounce {
                                self.last_announce = Some(now);
                                let transport = if *rm == 0 {
                                    StreamTransport::RtpUdp
                                } else {
                                    StreamTransport::Webrtc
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
                                let arrow = if self.preview_open {
                                    "a-1/4"
                                } else {
                                    "a-P"
                                };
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
                                if let Some(ref tx) = self.preview_texture {
                                    let sz = tx.size_vec2();
                                    let a = if sz.y > 0.0 { sz.x / sz.y } else { 1.6 };
                                    let avail_w = ui.available_width();
                                    ui.image(eframe::egui::load::SizedTexture {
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
                        self.receive.show(ui, duid);
                    }
                });
            });
        });
    }
}
