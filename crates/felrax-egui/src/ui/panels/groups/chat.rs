//! Group chat panel.

use crate::ui::components::ButtonSpec;
use crate::ui::components::tokens::{FM, FMONO, FS, R10, S6, S8, S10, SW};
use crate::ui::components::{
    ButtonContent, ButtonVariant, ComponentButtons, ComponentInputs, UiIcon, UiTheme,
};
use eframe::egui::{
    Align, Color32, Frame, Id, Layout, Margin, RichText, ScrollArea, Stroke, Ui, Vec2, vec2,
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    group::{Group, display_group_id},
    map::{ChatInput, ChatMessage, MapStateHandle},
    time::format_msg_time,
};

pub(super) enum GroupChat<'a> {
    Felrax(&'a Group),
    Tak {
        uid: &'a str,
        name: &'a str,
        subtitle: String,
        directed: Option<(std::collections::BTreeMap<String, String>, Vec<String>)>,
        can_send: bool,
    },
}

pub(super) fn show_group_chat(
    ui: &mut Ui,
    theme: UiTheme,
    target: GroupChat<'_>,
    map_state: &MapStateHandle,
    dispatcher: &DispatcherHandle,
    pending_read: &mut Option<String>,
    input: &mut String,
) -> bool {
    let (group, conversation_id, name, subtitle, can_send, directed) = match target {
        GroupChat::Felrax(g) => (
            Some(g),
            display_group_id(g.id),
            g.name.as_str(),
            format!("{} members", g.members.len()),
            true,
            None,
        ),
        GroupChat::Tak {
            uid,
            name,
            subtitle,
            directed,
            can_send,
        } => (None, uid.to_owned(), name, subtitle, can_send, directed),
    };
    let (messages, unread) = {
        let state = map_state.read();
        let chat = state.chat.read();
        (
            chat.messages(&conversation_id).unwrap_or(&[]).to_vec(),
            chat.unread
                .get(&conversation_id)
                .copied()
                .unwrap_or_default(),
        )
    };
    // Queue one mark-as-read request while waiting for the unread count to clear.
    if unread == 0 {
        *pending_read = None;
    } else if pending_read.as_deref() != Some(&conversation_id) {
        let request = match group {
            Some(g) => ChatInput::MarkGroupRead { group_id: g.id },
            None => ChatInput::MarkRead {
                uid: conversation_id.clone(),
            },
        };
        if dispatcher.dispatch_chat(request) {
            *pending_read = Some(conversation_id.clone());
        }
    }

    let mut back = false;
    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R10)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (_, back_rect) = ui.allocate_space(vec2(32.0, 32.0));
                if ComponentButtons::button(
                    ui,
                    ButtonSpec {
                        rect: back_rect,
                        theme,
                        label: "",
                        id: Id::unique("groups_chat_back"),
                        variant: ButtonVariant::Secondary,
                        content: ButtonContent::IconOnly(UiIcon::ArrowLeft),
                        enabled: true,
                    },
                ) {
                    back = true;
                }
                ui.add_space(S8);
                ui.vertical(|ui| {
                    ui.label(RichText::new(name).size(FM).color(theme.text));
                    ui.label(RichText::new(subtitle).size(FS).color(theme.text_muted));
                });
            });
            ui.add_space(S10);

            let input_height = 40.0;
            let spacing = S8;
            let messages_rect = ui.available_rect_before_wrap();
            let messages_rect = eframe::egui::Rect::from_min_max(
                messages_rect.min,
                eframe::egui::pos2(
                    messages_rect.max.x,
                    messages_rect.max.y - input_height - spacing,
                ),
            );
            let input_rect = eframe::egui::Rect::from_min_max(
                eframe::egui::pos2(messages_rect.min.x, messages_rect.max.y + spacing),
                eframe::egui::pos2(
                    messages_rect.max.x,
                    messages_rect.max.y + spacing + input_height,
                ),
            );

            ui.scope_builder(
                eframe::egui::UiBuilder::new().max_rect(messages_rect),
                |ui| {
                    ScrollArea::vertical()
                        .id_salt(&conversation_id)
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if messages.is_empty() {
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("No messages yet")
                                            .size(FS)
                                            .color(theme.text_muted),
                                    );
                                });
                            } else {
                                for message in &messages {
                                    draw_group_message(ui, theme, group, message);
                                    ui.add_space(S6);
                                }
                            }
                        });
                },
            );

            ui.scope_builder(eframe::egui::UiBuilder::new().max_rect(input_rect), |ui| {
                if !can_send {
                    ui.label(
                        RichText::new("Sending is unavailable for this TAK room")
                            .size(FS)
                            .color(theme.text_muted),
                    );
                    return;
                }
                ui.horizontal(|ui| {
                    let send_width = 30.0;
                    let input_width = (ui.available_width() - send_width - S8).max(1.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(input_width, 30.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ComponentInputs::chat_input(ui, theme, "groups_chat_input", input);
                        },
                    );
                    ui.add_space(S8);
                    let (_, send_rect) = ui.allocate_space(Vec2::new(send_width, 30.0));
                    let send = ComponentButtons::button(
                        ui,
                        ButtonSpec {
                            rect: send_rect,
                            theme,
                            label: "",
                            id: Id::unique("groups_chat_send"),
                            variant: ButtonVariant::Primary,
                            content: ButtonContent::IconOnly(UiIcon::Send),
                            enabled: true,
                        },
                    );
                    let enter = ui.input(|input| input.key_pressed(eframe::egui::Key::Enter));
                    if (send || enter)
                        && !input.trim().is_empty()
                        && dispatcher.dispatch_chat(match (group, directed.as_ref()) {
                            (Some(g), _) => ChatInput::SendGroupMessage {
                                group_id: g.id,
                                text: input.trim().to_owned(),
                            },
                            (None, Some((roster, recipients))) => ChatInput::SendTakRoom {
                                uid: conversation_id.clone(),
                                roster: roster.clone(),
                                recipients: recipients.clone(),
                                text: input.trim().to_owned(),
                            },
                            (None, None) => ChatInput::SendMessage {
                                to_uid: conversation_id.clone(),
                                text: input.trim().to_owned(),
                            },
                        })
                    {
                        ComponentInputs::clear_text_input("groups_chat_input", input);
                    }
                });
            });
        });

    back
}

fn draw_group_message(ui: &mut Ui, theme: UiTheme, group: Option<&Group>, message: &ChatMessage) {
    let bubble_color = if message.from_self {
        theme.chat_self
    } else {
        theme.chat_other
    };
    let time = format_msg_time(message.ts);
    let align = if message.from_self {
        Align::RIGHT
    } else {
        Align::LEFT
    };
    ui.with_layout(Layout::top_down(align), |ui| {
        if !message.from_self {
            let sender = if !message.sender_name.is_empty() {
                message.sender_name.as_str()
            } else {
                group
                    .and_then(|g| g.members.get(&message.sender_uid))
                    .map(|member| member.display_name.as_str())
                    .filter(|name| !name.is_empty())
                    .unwrap_or("Unknown sender")
            };
            ui.label(RichText::new(sender).color(theme.text_muted).size(FS));
        }
        ui.label(RichText::new(time).color(theme.text_muted).size(FMONO));
        Frame::NONE
            .fill(bubble_color)
            .corner_radius(6.0)
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width() * 0.75);
                ui.label(RichText::new(&message.text).color(Color32::WHITE).size(FM));
            });
    });
}
