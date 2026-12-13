//! Group chat panel for reusable UI widgets.

use crate::ui::components::ButtonSpec;
use crate::ui::components::tokens::{FM, FMONO, S6};
use crate::ui::components::{
    ButtonContent, ButtonVariant, ComponentButtons, ComponentInputs, ComponentWindows,
    FloatingWindowSpec, UiIcon, UiTheme,
};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{
    Align, Color32, Frame, Layout, Margin, RichText, ScrollArea, Ui, UiBuilder, Vec2, pos2,
};
use felrax_core::tak::{
    is_tak_broadcast_chatroom, parse_tak_server_contact_chat_id, parse_tak_server_group_chat_id,
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{ChatInput, ChatMessage, MapStateHandle, lat_lon_to_web_mercator},
    time::{format_device_last_report, format_msg_time},
};
use galileo::MapView;
use galileo_types::cartesian::CartesianPoint2d as _;
use std::cell::Cell;

pub struct Chat {
    map_state: MapStateHandle,
    dispatcher: DispatcherHandle,
    input_buffer: String,
    last_open: Cell<bool>,
}

impl Chat {
    pub fn new(map_state: MapStateHandle, dispatcher: DispatcherHandle) -> Self {
        Self {
            map_state,
            dispatcher,
            input_buffer: String::new(),
            last_open: Cell::new(false),
        }
    }

    pub fn is_open(&self) -> bool {
        if let Some(is_open) = self.map_state.try_read().and_then(|map_state| {
            map_state
                .chat
                .try_read()
                .map(|chat| chat.active_uid.is_some())
        }) {
            self.last_open.set(is_open);
        }
        self.last_open.get()
    }

    pub fn show(&mut self, ui: &mut Ui, view: &MapView, runtime: &UiRuntime) -> bool {
        let theme = UiTheme::tactical_dark();
        let horizontal_margin = if cfg!(target_os = "android") {
            15.0
        } else {
            0.0
        };
        let viewport_rect = ui.ctx().viewport_rect();
        let screen_width = viewport_rect.width();
        let frame_padding = if cfg!(target_os = "android") {
            30.0
        } else {
            0.0
        };
        let max_window_width = (screen_width - horizontal_margin * 2.0 - frame_padding).max(200.0);
        let (uid, record, messages, is_unread) = {
            let Some(map_state) = self.map_state.try_read() else {
                ui.ctx().request_repaint();
                return false;
            };
            let Some(chat) = map_state.chat.try_read() else {
                ui.ctx().request_repaint();
                return false;
            };
            let Some(uid) = chat.active_uid.clone() else {
                self.last_open.set(false);
                return false;
            };
            self.last_open.set(true);
            let target_uid = parse_tak_server_group_chat_id(&uid)
                .map(|(_, room)| room)
                .or_else(|| parse_tak_server_contact_chat_id(&uid).map(|(_, contact)| contact))
                .unwrap_or_else(|| uid.strip_prefix("takgroup:").unwrap_or(&uid));
            let record = map_state.pli.try_read().and_then(|pli| {
                pli.get(&uid)
                    .or_else(|| pli.get(target_uid))
                    .or_else(|| pli.get(&format!("tak:{target_uid}")))
                    .cloned()
            });
            let messages = chat.messages(&uid).unwrap_or(&[]).to_vec();
            let is_unread = chat.is_unread(&uid);
            (uid, record, messages, is_unread)
        };
        let server_group = parse_tak_server_group_chat_id(&uid);
        let server_contact = parse_tak_server_contact_chat_id(&uid);
        let is_group = server_group.is_some() || uid.starts_with("takgroup:");
        let target_uid = server_group
            .map(|(_, room)| room)
            .or_else(|| server_contact.map(|(_, contact)| contact))
            .unwrap_or_else(|| uid.strip_prefix("takgroup:").unwrap_or(&uid));
        let contact_name = if is_group {
            None
        } else if let Some((server_id, _)) = server_contact {
            runtime.tak_server_status(server_id).and_then(|status| {
                status
                    .contacts
                    .into_iter()
                    .find(|contact| contact.uid.eq_ignore_ascii_case(target_uid))
                    .map(|contact| contact.callsign)
            })
        } else {
            let server_ids = runtime.profile().try_read().map(|profile| {
                profile
                    .settings
                    .tak_servers
                    .iter()
                    .map(|server| server.id.clone())
                    .collect::<Vec<_>>()
            });
            server_ids.into_iter().flatten().find_map(|server_id| {
                runtime
                    .tak_server_status(&server_id)?
                    .contacts
                    .into_iter()
                    .find(|contact| contact.uid.eq_ignore_ascii_case(target_uid))
                    .map(|contact| contact.callsign)
            })
        };
        let display_name = contact_name
            .or_else(|| record.as_ref().map(|record| record.callsign.clone()))
            .unwrap_or_else(|| target_uid.to_owned());
        let mut window_pos = pos2(
            viewport_rect.right() - max_window_width - horizontal_margin - 12.0,
            viewport_rect.top() + 48.0,
        );
        if let Some(record) = record.as_ref() {
            let point = lat_lon_to_web_mercator(record.lat, record.lon);
            if let Some(screen_pos) = view.map_to_screen(point) {
                let desired_x = screen_pos.x() as f32 + 30.0;
                let window_x = if horizontal_margin > 0.0 {
                    horizontal_margin
                } else {
                    desired_x
                };
                window_pos = pos2(window_x, screen_pos.y() as f32 - 120.0);
            }
        }
        let header_text = if let Some(record) = record {
            let (age_str, repaint_after) = format_device_last_report(record.received_at);
            ui.ctx().request_repaint_after(repaint_after);
            format!("{display_name}: Last report {age_str}")
        } else {
            display_name
        };
        let send_enabled = tak_chat_send_enabled(&uid, runtime);

        let border_color = if is_unread {
            theme.danger
        } else {
            Color32::TRANSPARENT
        };

        let mut window_spec = FloatingWindowSpec::new(
            ui.make_persistent_id(("chat_window", uid.as_str())),
            header_text,
            window_pos,
        )
        .default_size(Vec2::new(max_window_width.min(420.0), 300.0))
        .min_size(Vec2::new(200.0, 150.0))
        .max_size(Vec2::new(max_window_width, f32::INFINITY))
        .inner_margin(Margin::symmetric(15, 10))
        .border_color(border_color);
        if cfg!(target_os = "android") {
            let bounds = eframe::egui::Rect::from_min_max(
                pos2(
                    viewport_rect.left() + horizontal_margin,
                    viewport_rect.top(),
                ),
                pos2(
                    viewport_rect.right() - horizontal_margin,
                    viewport_rect.bottom(),
                ),
            );
            window_spec = window_spec.constrain_to(bounds);
        }

        let result = ComponentWindows::floating_window(ui, window_spec, |ui| {
            self.show_window_body(ui, theme, &uid, &messages, send_enabled);
        });

        if result.close_clicked {
            self.dispatcher.dispatch_chat(ChatInput::Close);
            self.last_open.set(false);
            return false;
        }

        if result.expanded && is_unread {
            self.dispatcher
                .dispatch_chat(ChatInput::MarkRead { uid: uid.clone() });
            ui.ctx().request_repaint();
            return true;
        }
        false
    }

    fn show_window_body(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        uid: &str,
        messages: &[ChatMessage],
        send_enabled: bool,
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
            self.show_input_row(ui, theme, uid, send_enabled);
        });
    }

    fn show_input_row(&mut self, ui: &mut Ui, theme: UiTheme, uid: &str, send_enabled: bool) {
        ui.horizontal(|ui| {
            let input_width = ui.available_width() - 40.0;

            ui.allocate_ui_with_layout(
                Vec2::new(input_width, 30.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ComponentInputs::chat_input(ui, theme, "chat_box", &mut self.input_buffer);
                },
            );

            let (_, send_rect) = ui.allocate_space(Vec2::new(30.0, 30.0));
            let send_clicked = ComponentButtons::button(
                ui,
                ButtonSpec {
                    rect: send_rect,
                    theme,
                    label: "",
                    id: ui.make_persistent_id(("chat_send", uid)),
                    variant: ButtonVariant::Primary,
                    content: ButtonContent::IconOnly(UiIcon::Send),
                    enabled: send_enabled,
                },
            );

            let enter_pressed = ui.input(|input| input.key_pressed(eframe::egui::Key::Enter));

            if send_enabled
                && (send_clicked || enter_pressed)
                && !self.input_buffer.trim().is_empty()
            {
                let text = self.input_buffer.trim().to_owned();

                if self.dispatcher.dispatch_chat(ChatInput::SendMessage {
                    to_uid: uid.to_owned(),
                    text,
                }) {
                    ComponentInputs::clear_text_input("chat_box", &mut self.input_buffer);
                }
            }
        });
    }
}

fn tak_chat_send_enabled(uid: &str, runtime: &UiRuntime) -> bool {
    if let Some((server_id, room)) = parse_tak_server_group_chat_id(uid) {
        let server = {
            let profile = runtime.profile();
            let profile = profile.read();
            profile
                .settings
                .tak_servers
                .iter()
                .find(|server| server.id == server_id)
                .cloned()
        };
        let Some(server) = server.filter(|server| server.enabled) else {
            return false;
        };
        if is_tak_broadcast_chatroom(room) {
            return server.tak_broadcast_chat_enabled;
        }
        return runtime
            .tak_server_group_status(server_id)
            .is_some_and(|status| {
                status.groups.iter().any(|group| {
                    group.name.eq_ignore_ascii_case(room) && group.outbound && group.active_outbound
                })
            });
    }
    if let Some((server_id, _)) = parse_tak_server_contact_chat_id(uid) {
        let profile = runtime.profile();
        let profile = profile.read();
        return profile
            .settings
            .tak_servers
            .iter()
            .any(|server| server.id == server_id && server.enabled);
    }
    true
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
