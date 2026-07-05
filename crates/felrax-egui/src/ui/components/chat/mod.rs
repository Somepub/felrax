use eframe::egui::{
    Align, Color32, Frame, Id, Layout, Margin, RichText, ScrollArea, Stroke, Ui, UiBuilder, Vec2,
    Window, pos2,
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{chat::ChatMessage, controller::ChatInput, state::MapStateHandle},
    util::time::{format_device_last_report, format_msg_time},
};
use galileo::Map;
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geo::{Crs, NewGeoPoint as _, impls::GeoPoint2d},
};

use crate::util::input::chat_input;

pub struct Chat {
    map_state: MapStateHandle,
    dispatcher: DispatcherHandle,
    input_buffer: String,
}

impl Chat {
    pub fn new(map_state: MapStateHandle, dispatcher: DispatcherHandle) -> Self {
        Self {
            map_state,
            dispatcher,
            input_buffer: String::new(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, map: &mut Map) {
        let (uid, window_pos, header_text, messages, is_unread) = {
            let map_state = self.map_state.read();

            let chat = map_state.chat.read();

            let Some(uid) = &chat.active_uid else {
                return;
            };

            let uid = uid.clone();

            let pli = map_state.pli.read();

            let Some(record) = pli.get(&uid) else {
                return;
            };

            let point = project_location(record.lat, record.lon);

            let Some(screen_pos) = map.view().map_to_screen(point) else {
                return;
            };

            let window_pos = pos2(screen_pos.x() as f32 + 30.0, screen_pos.y() as f32 - 120.0);

            let (age_str, repaint_after) = format_device_last_report(record.ts);
            ui.ctx().request_repaint_after(repaint_after);

            let header_text = format!("{}: Last report {}", record.callsign, age_str);
            let messages = chat.messages(&uid).unwrap_or(&[]).to_vec();
            let is_unread = chat.is_unread(&uid);

            (uid, window_pos, header_text, messages, is_unread)
        };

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
            .default_size(Vec2::new(420.0, 300.0))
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
                            ui.spacing_mut().item_spacing = Vec2::ZERO;

                            for msg in &messages {
                                draw_message(ui, msg);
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
                            .add_sized(Vec2::new(30.0, 30.0), eframe::egui::Button::new("➤"))
                            .clicked();

                        let enter_pressed = ui.input(|i| i.key_pressed(eframe::egui::Key::Enter));

                        if (send_clicked || enter_pressed) && !self.input_buffer.trim().is_empty() {
                            let text = self.input_buffer.trim().to_string();

                            self.dispatcher.dispatch_chat(ChatInput::SendMessage {
                                to_uid: uid.clone(),
                                text,
                            });

                            self.input_buffer.clear();
                        }
                    });
                });
            });

        let is_expanded = response.map(|r| r.inner.is_some()).unwrap_or(false);

        if is_expanded && is_unread {
            self.dispatcher
                .dispatch_chat(ChatInput::MarkRead { uid: uid.clone() });

            map.redraw();
            ui.ctx().request_repaint();
        }
    }
}

fn draw_message(ui: &mut Ui, msg: &ChatMessage) {
    let bubble_color = if msg.from_self {
        Color32::from_rgb(37, 99, 235)
    } else {
        Color32::from_rgb(55, 65, 81)
    };

    let time_str = format_msg_time(msg.ts);

    if msg.from_self {
        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
            ui.label(
                RichText::new(&time_str)
                    .color(Color32::from_gray(160))
                    .size(10.0),
            );
        });

        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
            ui.set_min_width(ui.available_width());

            Frame::NONE
                .fill(bubble_color)
                .corner_radius(6.0)
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width() * 0.75);
                    ui.label(RichText::new(&msg.text).color(Color32::WHITE).size(14.0));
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
                    ui.label(RichText::new(&msg.text).color(Color32::WHITE).size(14.0));
                });
        });
    }
}

fn project_location(lat: f64, lon: f64) -> Point2 {
    let projected = Crs::EPSG3857
        .get_projection::<GeoPoint2d, Point2>()
        .and_then(|projection| projection.project(&GeoPoint2d::latlon(lat, lon)))
        .expect("projection failed");

    Point2::new(projected.x(), projected.y())
}
