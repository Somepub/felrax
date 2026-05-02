use std::collections::HashMap;

use eframe::egui::{self, Align2};

#[derive(Clone)]
pub struct StreamInfo {
    pub stream_uid: String,
    pub stream_url: String,
}

pub struct CameraFeedPanel {
    pub streams: HashMap<String, StreamInfo>,
}

impl CameraFeedPanel {
    pub fn new() -> Self {
        Self {
            streams: HashMap::new(),
        }
    }

    pub fn streams_empty(&self) -> bool {
        self.streams.is_empty()
    }

    pub fn upsert_stream(&mut self, uid: String, url: String, active: bool) {
        if active {
            self.streams.insert(
                uid.clone(),
                StreamInfo {
                    stream_uid: uid,
                    stream_url: url,
                },
            );
        } else {
            self.streams.remove(&uid);
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        show: bool,
        camera_sending: &mut bool,
        device_uid: &str,
        plugin_bus: Option<&felrax_core::plugin::bus::PluginBus>,
    ) {
        if !show {
            return;
        }

        egui::Window::new("📷 Camera Feed")
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .resizable(true)
            .collapsible(false)
            .default_width(360.0)
            .show(ui.ctx(), |ui| {
                // Broadcast toggle
                ui.horizontal(|ui| {
                    let (label, color) = if *camera_sending {
                        ("⏹  Stop broadcasting", egui::Color32::from_rgb(200, 60, 60))
                    } else {
                        (
                            "📡  Start broadcasting",
                            egui::Color32::from_rgb(60, 160, 60),
                        )
                    };

                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(label).color(egui::Color32::WHITE),
                            )
                            .fill(color),
                        )
                        .clicked()
                    {
                        *camera_sending = !*camera_sending;
                        #[cfg(target_os = "android")]
                        {
                            use felrax_core::camera::android::{GRPC_HOST, GRPC_PORT};
                            if *camera_sending {
                                felrax_core::camera::android::start_capture(device_uid);
                                if let Some(bus) = plugin_bus {
                                    felrax_core::camera::announce_stream(
                                        bus, device_uid, GRPC_HOST, GRPC_PORT, true,
                                    );
                                }
                            } else {
                                felrax_core::camera::android::stop_capture();
                                if let Some(bus) = plugin_bus {
                                    felrax_core::camera::announce_stream(
                                        bus, device_uid, "", 0, false,
                                    );
                                }
                            }
                        }
                        #[cfg(not(target_os = "android"))]
                        {
                            let _ = (device_uid, plugin_bus);
                        }
                    }
                });

                ui.separator();

                if self.streams.is_empty() {
                    ui.label("No active streams from other devices.");
                    return;
                }

                ui.label(
                    egui::RichText::new("Active streams — click to open in browser:")
                        .small()
                        .color(egui::Color32::GRAY),
                );
                ui.add_space(4.0);

                let streams: Vec<StreamInfo> = self.streams.values().cloned().collect();
                for s in &streams {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&s.stream_uid)
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    // WebRTC browser viewer
                                    ui.hyperlink_to("▶ WebRTC", &s.stream_url);
                                    // RTSP link (port 8554)
                                    let rtsp = s
                                        .stream_url
                                        .replace("http://", "rtsp://")
                                        .replace(":8889", ":8554");
                                    ui.hyperlink_to("RTSP", rtsp);
                                    // HLS link (port 8888)
                                    let hls = format!(
                                        "{}/index.m3u8",
                                        s.stream_url.replace(":8889", ":8888")
                                    );
                                    ui.hyperlink_to("HLS", hls);
                                },
                            );
                        });
                        ui.label(
                            egui::RichText::new(&s.stream_url)
                                .small()
                                .color(egui::Color32::GRAY),
                        );
                    });
                    ui.add_space(4.0);
                }
            });
    }
}
