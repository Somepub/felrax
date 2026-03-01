use eframe::egui::{
    self, Align, Color32, Frame, Layout, Margin, RichText, ScrollArea, Ui, UiBuilder, Vec2, Window,
    pos2,
};
use felrax_core::device::Device;
use felrax_core::plugin::bus::PluginBus;
use galileo::Map;
use galileo_types::{cartesian::CartesianPoint2d as _, geometry::Geom};
use std::sync::Arc;
use std::time::Instant;

use crate::overlay::OverlayHandle;
use crate::overlay::chat::ChatMessage;
use crate::util::input::chat_input;
use crate::util::plugin::publish_chat_message;

pub struct Chat {
    overlay_state: OverlayHandle,
    input_buffer: String,
    device: Device,
    plugin_bus: Option<Arc<PluginBus>>,
}

impl Chat {
    pub fn new(
        overlay_state: OverlayHandle,
        device: Device,
        plugin_bus: Option<Arc<PluginBus>>,
    ) -> Self {
        Self {
            overlay_state,
            input_buffer: String::new(),
            device,
            plugin_bus,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, map: &Map) {
        let (uid, window_pos, header_text, messages) = {
            let overlay_read = self.overlay_state.read();
            let chat_read = overlay_read.chat.read();

            let Some(uid) = &chat_read.active_uid else {
                return;
            };

            let uid = uid.clone();

            let pli_read = overlay_read.pli.read();
            let Some(layer) = &pli_read.layer else {
                return;
            };

            let layer_read = layer.read();
            let Some(feature_id) = pli_read.features.get(&uid) else {
                return;
            };

            let Some(feature) = layer_read.features().get(*feature_id) else {
                return;
            };

            let Geom::Point(p) = feature.geom else {
                return;
            };

            let Some(screen_pos) = map.view().map_to_screen(p) else {
                return;
            };

            let window_pos = pos2(screen_pos.x() as f32 + 30.0, screen_pos.y() as f32 - 120.0);

            let header_text = format!("{}: Last report {}", feature.callsign, feature.ts);

            let messages: Vec<ChatMessage> = chat_read.messages(&uid).unwrap_or(&[]).to_vec();

            (uid, window_pos, header_text, messages)
        };

        #[cfg(not(target_os = "android"))]
        let chat_window_w = 420.0;
        #[cfg(not(target_os = "android"))]
        let chat_window_h = 300.0;

        #[cfg(target_os = "android")]
        let chat_window_w = 260.0;
        #[cfg(target_os = "android")]
        let chat_window_h = 220.0;

        Window::new(RichText::new(header_text).size(14.0).strong())
            .collapsible(false)
            .resizable(false)
            .fixed_pos(window_pos)
            .fixed_size(Vec2::new(chat_window_w, chat_window_h))
            .frame(
                Frame::NONE
                    .fill(Color32::from_rgb(20, 20, 20))
                    .inner_margin(Margin::same(10)),
            )
            .show(ui.ctx(), |ui| {
                let rect = ui.max_rect();

                let input_height = 40.0;
                let spacing = 8.0;

                let messages_rect = egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.max.x, rect.max.y - input_height - spacing),
                );

                let input_rect = egui::Rect::from_min_max(
                    egui::pos2(rect.min.x, rect.max.y - input_height),
                    rect.max,
                );

                ui.scope_builder(UiBuilder::new().max_rect(messages_rect), |ui| {
                    ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                        for msg in &messages {
                            let bubble_color = if msg.from_self {
                                Color32::from_rgb(37, 99, 235)
                            } else {
                                Color32::from_rgb(55, 65, 81)
                            };

                            let layout = if msg.from_self {
                                Layout::right_to_left(Align::TOP)
                            } else {
                                Layout::left_to_right(Align::TOP)
                            };

                            ui.with_layout(layout, |ui| {
                                Frame::NONE
                                    .fill(bubble_color)
                                    .corner_radius(6.0)
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(&msg.text)
                                                .color(Color32::WHITE)
                                                .size(14.0),
                                        );
                                    });
                            });

                            ui.add_space(6.0);
                        }
                    });
                });

                ui.scope_builder(UiBuilder::new().max_rect(input_rect), |ui| {
                    ui.horizontal(|ui| {
                        let input_width = ui.available_width() - 40.0;

                        ui.allocate_ui_with_layout(
                            Vec2::new(input_width, 30.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                chat_input(ui, "chat_box", &mut self.input_buffer);
                            },
                        );

                        let send_clicked = ui
                            .add_sized(Vec2::new(30.0, 30.0), egui::Button::new("➤"))
                            .clicked();

                        let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));

                        if (send_clicked || enter_pressed) && !self.input_buffer.trim().is_empty() {
                            let text = self.input_buffer.trim().to_string();
                            let overlay_read = self.overlay_state.read();
                            let mut chat_write = overlay_read.chat.write();

                            chat_write.push_message(
                                uid.clone(),
                                ChatMessage {
                                    text: text.clone(),
                                    timestamp: Instant::now(),
                                    from_self: true,
                                },
                            );

                            if let Some(bus) = &self.plugin_bus {
                                publish_chat_message(bus, &self.device.uid, &uid, &text);
                            }

                            self.input_buffer.clear();
                        }
                    });
                });
            });
    }
}
