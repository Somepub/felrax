use eframe::egui::{
    Align, Color32, Frame, Id, Layout, Margin, RichText, ScrollArea, Stroke, Ui, UiBuilder, Vec2,
    Window, pos2,
};
use felrax_core::device::Device;
use felrax_core::group::PUBLIC_ID;
use felrax_core::map::OverlayHandle;
use felrax_core::map::chat::ChatMessage;
use felrax_core::plugin::bus::PluginBus;
use felrax_core::util::time::{format_device_last_report, format_msg_time};
use galileo::Map;
use galileo_types::{cartesian::CartesianPoint2d as _, geometry::Geom};
use short_uuid::short;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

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

    pub fn show(&mut self, ui: &mut Ui, map: &mut Map) {
        let (uid, window_pos, header_text, messages, is_unread) = {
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

            let (age_str, repaint_after) = format_device_last_report(feature.ts);
            let header_text = format!("{}: Last report {}", feature.callsign, age_str);
            ui.ctx().request_repaint_after(repaint_after);

            let messages: Vec<ChatMessage> = chat_read.messages(&uid).unwrap_or(&[]).to_vec();
            let is_unread = chat_read.is_unread(&uid);

            (uid, window_pos, header_text, messages, is_unread)
        };

        #[cfg(not(target_os = "android"))]
        let chat_window_w = 420.0;
        #[cfg(not(target_os = "android"))]
        let chat_window_h = 300.0;

        #[cfg(target_os = "android")]
        let chat_window_w = 260.0;
        #[cfg(target_os = "android")]
        let chat_window_h = 220.0;

        let border_color = if is_unread {
            Color32::from_rgb(239, 68, 68)
        } else {
            Color32::TRANSPARENT
        };

        let response = Window::new(RichText::new(header_text).size(14.0).strong())
            .id(Id::new(&uid))
            .collapsible(true)
            .resizable(true)
            .default_pos(window_pos)
            .default_size(Vec2::new(chat_window_w, chat_window_h))
            .min_size(Vec2::new(200.0, 150.0))
            .frame(
                Frame::NONE
                    .fill(Color32::from_rgb(20, 20, 20))
                    .stroke(Stroke::new(2.0, border_color))
                    .inner_margin(Margin::same(10)),
            )
            .show(ui.ctx(), |ui| {
                let rect = ui.max_rect();

                let input_height = 40.0;
                let spacing = 8.0;

                let messages_rect = eframe::egui::Rect::from_min_max(
                    rect.min,
                    eframe::egui::pos2(rect.max.x, rect.max.y - input_height - spacing),
                );

                let input_rect = eframe::egui::Rect::from_min_max(
                    eframe::egui::pos2(rect.min.x, rect.max.y - input_height),
                    rect.max,
                );

                ui.scope_builder(UiBuilder::new().max_rect(messages_rect), |ui| {
                    ScrollArea::vertical()
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);
                            for msg in &messages {
                                let bubble_color = if msg.from_self {
                                    Color32::from_rgb(37, 99, 235)
                                } else {
                                    Color32::from_rgb(55, 65, 81)
                                };

                                let time_str = format_msg_time(msg.ts);

                                if msg.from_self {
                                    // timestamp right-aligned
                                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                                        ui.label(
                                            RichText::new(&time_str)
                                                .color(Color32::from_gray(160))
                                                .size(10.0),
                                        );
                                    });
                                    // bubble right-aligned, sized to content
                                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                                        ui.set_min_width(ui.available_width());
                                        Frame::NONE
                                            .fill(bubble_color)
                                            .corner_radius(6.0)
                                            .inner_margin(Margin::symmetric(8, 6))
                                            .show(ui, |ui| {
                                                ui.set_max_width(ui.available_width() * 0.75);
                                                ui.label(
                                                    RichText::new(&msg.text)
                                                        .color(Color32::WHITE)
                                                        .size(14.0),
                                                );
                                            });
                                    });
                                } else {
                                    ui.with_layout(Layout::left_to_right(Align::TOP), |ui| {
                                        ui.label(
                                            RichText::new(&time_str)
                                                .color(Color32::from_gray(160))
                                                .size(10.0),
                                        );
                                    });
                                    ui.with_layout(Layout::left_to_right(Align::TOP), |ui| {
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
                                }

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
                            .add_sized(Vec2::new(30.0, 30.0), eframe::egui::Button::new("az$"))
                            .clicked();

                        let enter_pressed = ui.input(|i| i.key_pressed(eframe::egui::Key::Enter));

                        if (send_clicked || enter_pressed) && !self.input_buffer.trim().is_empty() {
                            #[cfg(target_os = "android")]
                            felrax_core::android_ime::with_ime(|ime| {
                                ime.hide_keyboard("chat_box");
                            });
                            let text = self.input_buffer.trim().to_string();
                            let overlay_read = self.overlay_state.read();
                            let mut chat_write = overlay_read.chat.write();

                            chat_write.push_message(
                                uid.clone(),
                                ChatMessage {
                                    uid: short!().to_string(),
                                    text: text.clone(),
                                    ts: SystemTime::now()
                                        .duration_since(UNIX_EPOCH)
                                        .unwrap_or_default()
                                        .as_secs(),
                                    from_self: true,
                                },
                            );

                            if let Some(bus) = &self.plugin_bus {
                                publish_chat_message(bus, &self.device.uid, &uid, &text, PUBLIC_ID);
                            }

                            self.input_buffer.clear();
                        }
                    });
                });
            });

        let is_expanded = response.map(|r| r.inner.is_some()).unwrap_or(false);
        if is_expanded && is_unread {
            self.overlay_state.read().chat.write().mark_read(&uid);
            let changed = self
                .overlay_state
                .read()
                .pli
                .write()
                .set_unread(&uid, false);
            if changed {
                map.redraw();
                ui.ctx().request_repaint();
            }
        }
    }
}
