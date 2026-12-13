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
    group::{Group, GroupId, display_group_id},
    map::{ChatInput, ChatMessage, MapStateHandle},
    time::format_msg_time,
};

pub(super) fn show_group_chat(
    ui: &mut Ui,
    theme: UiTheme,
    group: &Group,
    map_state: &MapStateHandle,
    dispatcher: &DispatcherHandle,
    pending_read: &mut Option<GroupId>,
    input: &mut String,
) -> bool {
    let group_id = group.id;
    let conversation_id = display_group_id(group_id);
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
    } else if *pending_read != Some(group_id)
        && dispatcher.dispatch_chat(ChatInput::MarkGroupRead { group_id })
    {
        *pending_read = Some(group_id);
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
                    ui.label(RichText::new(&group.name).size(FM).color(theme.text));
                    ui.label(
                        RichText::new(format!("{} members", group.members.len()))
                            .size(FS)
                            .color(theme.text_muted),
                    );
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
                        && dispatcher.dispatch_chat(ChatInput::SendGroupMessage {
                            group_id,
                            text: input.trim().to_owned(),
                        })
                    {
                        ComponentInputs::clear_text_input("groups_chat_input", input);
                    }
                });
            });
        });

    back
}

fn draw_group_message(ui: &mut Ui, theme: UiTheme, group: &Group, message: &ChatMessage) {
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
                    .members
                    .get(&message.sender_uid)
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
