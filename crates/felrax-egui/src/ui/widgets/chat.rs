use crate::ui::components::tokens::*;
use crate::ui::components::{
    ButtonContent, ButtonVariant, ComponentButtons, ComponentInputs, ComponentWindows,
    FloatingWindowSpec, UiIcon, UiTheme,
};
use eframe::egui::{
    Align, Color32, Frame, Id, Layout, Margin, RichText, ScrollArea, Ui, UiBuilder, Vec2, pos2,
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{ChatInput, ChatMessage, MapStateHandle, lat_lon_to_web_mercator},
    time::{format_device_last_report, format_msg_time},
};
use galileo::Map;
use galileo_types::cartesian::CartesianPoint2d as _;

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

    pub fn is_open(&self) -> bool {
        let map_state = self.map_state.read();
        let is_open = map_state.chat.read().active_uid.is_some();
        is_open
    }

    pub fn show(&mut self, ui: &mut Ui, map: &mut Map) {
        let theme = UiTheme::tactical_dark();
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

            let point = lat_lon_to_web_mercator(record.lat, record.lon);

            let Some(screen_pos) = map.view().map_to_screen(point) else {
                return;
            };

            let window_pos = pos2(screen_pos.x() as f32 + 30.0, screen_pos.y() as f32 - 120.0);

            let (age_str, repaint_after) = format_device_last_report(record.received_at);
            ui.ctx().request_repaint_after(repaint_after);

            let header_text = format!("{}: Last report {}", record.callsign, age_str);
            let messages = chat.messages(&uid).unwrap_or(&[]).to_vec();
            let is_unread = chat.is_unread(&uid);

            (uid, window_pos, header_text, messages, is_unread)
        };

        let border_color = if is_unread {
            theme.danger
        } else {
            Color32::TRANSPARENT
        };

        let result = ComponentWindows::floating_window(
            ui,
            FloatingWindowSpec::new(
                Id::new(("chat_window", uid.as_str())),
                header_text,
                window_pos,
            )
            .default_size(Vec2::new(420.0, 300.0))
            .min_size(Vec2::new(200.0, 150.0))
            .border_color(border_color),
            |ui| {
                self.show_window_body(ui, theme, &uid, &messages);
            },
        );

        if result.close_clicked {
            self.dispatcher.dispatch_chat(ChatInput::Close);
            return;
        }

        if result.expanded && is_unread {
            self.dispatcher
                .dispatch_chat(ChatInput::MarkRead { uid: uid.clone() });

            map.redraw();
            ui.ctx().request_repaint();
        }
    }

    fn show_window_body(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        uid: &str,
        messages: &[ChatMessage],
    ) {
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

                    for message in messages {
                        draw_message(ui, theme, message);
                        ui.add_space(S6);
                    }
                });
        });

        ui.scope_builder(UiBuilder::new().max_rect(input_rect), |ui| {
            self.show_input_row(ui, theme, uid);
        });
    }

    fn show_input_row(&mut self, ui: &mut Ui, theme: UiTheme, uid: &str) {
        ui.horizontal(|ui| {
            let input_width = ui.available_width() - 40.0;

            ui.allocate_ui_with_layout(
                Vec2::new(input_width, 30.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ComponentInputs::chat_input(ui, theme, "chat_box", &mut self.input_buffer);
                },
            );

            let (send_rect, _) =
                ui.allocate_exact_size(Vec2::new(30.0, 30.0), eframe::egui::Sense::hover());
            let send_clicked = ComponentButtons::button(
                ui,
                send_rect,
                theme,
                "",
                Id::new("chat_send"),
                ButtonVariant::Primary,
                ButtonContent::IconOnly(UiIcon::Send),
                true,
            );

            let enter_pressed = ui.input(|input| input.key_pressed(eframe::egui::Key::Enter));

            if (send_clicked || enter_pressed) && !self.input_buffer.trim().is_empty() {
                let text = self.input_buffer.trim().to_owned();

                self.dispatcher.dispatch_chat(ChatInput::SendMessage {
                    to_uid: uid.to_owned(),
                    text,
                });

                self.input_buffer.clear();
            }
        });
    }
}

fn draw_message(ui: &mut Ui, theme: UiTheme, msg: &ChatMessage) {
    let bubble_color = if msg.from_self {
        theme.chat_self
    } else {
        theme.chat_other
    };

    let time_str = format_msg_time(msg.ts);

    if msg.from_self {
        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
            ui.label(RichText::new(&time_str).color(theme.text_muted).size(FMONO));
        });

        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
            ui.set_min_width(ui.available_width());

            Frame::NONE
                .fill(bubble_color)
                .corner_radius(6.0)
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width() * 0.75);
                    ui.label(RichText::new(&msg.text).color(theme.text).size(FM));
                });
        });

        return;
    }

    ui.with_layout(Layout::left_to_right(Align::TOP), |ui| {
        ui.label(RichText::new(&time_str).color(theme.text_muted).size(FMONO));
    });

    ui.with_layout(Layout::left_to_right(Align::TOP), |ui| {
        Frame::NONE
            .fill(bubble_color)
            .corner_radius(6.0)
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width() * 0.75);
                ui.label(RichText::new(&msg.text).color(theme.text).size(FM));
            });
    });
}
