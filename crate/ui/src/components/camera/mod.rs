use eframe::egui::{
    Align, Button, Color32, ColorImage, ComboBox, Context, Frame, Id, Layout, RichText, Slider,
    TextureHandle, TextureOptions, Ui, Vec2, Window, vec2,
};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::components::camera::receive::RgbaFrame;
use felrax_core::{
    dispatcher::DispatcherHandle, felrax_message::StreamTransport, map::controller::CameraInput,
    profile::ProfileStoreHandle,
};

pub mod receive;
pub use receive::StreamPanel;

pub struct CameraFeedPanel {
    pub receive: StreamPanel,
    dispatcher: DispatcherHandle,
    profile_store: ProfileStoreHandle,

    camera_fps: i32,
    camera_bitrate: i32,
    camera_width: i32,
    camera_height: i32,
    camera_front: bool,
    camera_iframe: i32,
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
}

impl CameraFeedPanel {
    pub fn new(dispatcher: DispatcherHandle, profile_store: ProfileStoreHandle) -> Self {
        Self {
            receive: StreamPanel::new(),
            dispatcher,
            profile_store,
            camera_fps: 30,
            camera_bitrate: 4_000_000,
            camera_width: 640,
            camera_height: 480,
            camera_front: false,
            camera_iframe: 1,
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
            self.camera_fps,
            self.camera_bitrate,
            self.camera_width,
            self.camera_height,
            self.camera_front,
            self.camera_iframe,
        );
    }

    fn transport(&self, rm: u8) -> StreamTransport {
        if rm == 0 {
            StreamTransport::RtpUdp
        } else {
            StreamTransport::Webrtc
        }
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
            let opts = [
                (1_000_000, "Low"),
                (2_500_000, "Medium"),
                (4_000_000, "High"),
                (8_000_000, "Ultra"),
            ];

            let label = opts
                .iter()
                .find(|(v, _)| *v == self.camera_bitrate)
                .map(|(_, label)| *label)
                .unwrap_or("High");

            ComboBox::from_id_salt("bitrate")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (value, label) in opts {
                        ui.selectable_value(&mut self.camera_bitrate, value, label);
                    }
                });
        });

        row(ui, narrow, "Quality:", |ui| {
            let opts = [(1, "Speed"), (2, "Balanced"), (5, "Smaller")];

            let label = opts
                .iter()
                .find(|(v, _)| *v == self.camera_iframe)
                .map(|(_, label)| *label)
                .unwrap_or("Balanced");

            ComboBox::from_id_salt("iframe_quality")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (value, label) in opts {
                        ui.selectable_value(&mut self.camera_iframe, value, label);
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
        camera_streaming: &mut bool,
        route_mode: &mut u8,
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
                        self.show_stream_tab(ui, camera_streaming, route_mode);
                    } else {
                        let own_uid = self.profile_store.profile().read().identity.uid.clone();
                        self.receive.show(ui, &own_uid);
                    }
                });
            });
        });
    }

    fn show_stream_tab(&mut self, ui: &mut Ui, camera_streaming: &mut bool, route_mode: &mut u8) {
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

            ui.selectable_value(route_mode, 1, "Public");
            ui.selectable_value(route_mode, 0, "Local");
        });

        self.show_stream_settings(ui);

        ui.add_space(4.0);

        let is_mobile = cfg!(target_os = "android");
        let btn_h = if is_mobile { 34.0 } else { 22.0 };

        let (txt, clr) = if *camera_streaming {
            ("Stop Streaming", Color32::from_rgb(200, 60, 60))
        } else {
            ("Start Streaming", Color32::from_rgb(60, 160, 60))
        };

        let clicked = ui
            .with_layout(Layout::top_down(Align::Center), |ui| {
                ui.add(
                    Button::new(RichText::new(txt).color(Color32::WHITE))
                        .fill(clr)
                        .min_size(Vec2::new(200.0, btn_h)),
                )
            })
            .inner
            .clicked();

        if clicked {
            *camera_streaming = !*camera_streaming;

            if *camera_streaming {
                if self.preview_open {
                    self.start_preview_decoder();
                }

                self.dispatcher
                    .dispatch_camera(CameraInput::StartStreaming {
                        transport: self.transport(*route_mode),
                        width: self.camera_width as u32,
                        height: self.camera_height as u32,
                        fps: self.camera_fps as u32,
                        bitrate: self.camera_bitrate as u32,
                        iframe: self.camera_iframe as u32,
                        front: self.camera_front,
                        #[cfg(not(target_os = "android"))]
                        camera_device: self.camera_device,
                    });
            } else {
                self.stop_preview_decoder();

                self.dispatcher.dispatch_camera(CameraInput::StopStreaming {
                    transport: self.transport(*route_mode),
                });
            }
        }

        if *camera_streaming {
            ui.add_space(6.0);
            ui.separator();

            ui.horizontal(|ui| {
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
            });

            if self.preview_open {
                if let Some(ref texture) = self.preview_texture {
                    let size = texture.size_vec2();
                    let aspect = if size.y > 0.0 { size.x / size.y } else { 1.6 };
                    let width = ui.available_width();

                    ui.image(eframe::egui::load::SizedTexture {
                        id: texture.id(),
                        size: vec2(width, width / aspect),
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
    }
}
