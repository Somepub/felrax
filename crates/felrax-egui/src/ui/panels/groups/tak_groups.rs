use crate::{
    ui::components::{
        ActionButtonSpec, ButtonContent, ButtonSize, ButtonSpec, ButtonVariant, ComponentButtons,
        ComponentLayout, UiIcon, UiTheme,
        tokens::{F8, F9, FM, FS, R4, R10, S4, S6, S8, S12, SW},
    },
    ui_runtime::UiRuntime,
};
use eframe::egui::{Align, Frame, Id, Layout, Margin, RichText, Stroke, Ui, vec2};
use felrax_core::{
    map::ChatInput,
    profile::{TakServer, TakServerContact},
    tak::{
        TAK_BROADCAST_CHATROOM, is_tak_broadcast_chatroom, parse_tak_server_group_chat_id,
        tak_server_contact_chat_id, tak_server_group_chat_id,
    },
};

pub(super) fn show_tak_virtual_groups(
    ui: &mut Ui,
    theme: UiTheme,
    runtime: &UiRuntime,
    servers: &mut [TakServer],
) -> bool {
    if !servers.iter().any(|server| server.enabled) {
        return false;
    }

    ui.add_space(S12);
    ComponentLayout::section_title(ui, theme, "ATAK GROUPS");
    ui.add_space(S8);

    let mut profile_changed = false;
    for server in servers.iter_mut().filter(|server| server.enabled) {
        let status = runtime.tak_server_status(&server.id);
        if let Some(status) = status.as_ref() {
            if !status.groups.checked {
                ui.label(
                    RichText::new(format!("{} · Loading groups…", server.name))
                        .size(F9)
                        .color(theme.text_muted),
                );
                ui.add_space(S6);
            } else if status.groups.groups.is_empty() && status.groups.error.is_none() {
                ui.label(
                    RichText::new(format!("{} · No assigned TAK groups", server.name))
                        .size(F9)
                        .color(theme.text_muted),
                );
                ui.add_space(S6);
            } else if let Some(error) = &status.groups.error {
                ui.label(
                    RichText::new(format!("{} · {error}", server.name))
                        .size(F8)
                        .color(theme.danger),
                );
                ui.add_space(S6);
            }

            let mut groups = status.groups.groups.clone();
            let mut groups_changed = false;
            for group in &mut groups {
                if is_tak_broadcast_chatroom(&group.name) {
                    continue;
                }
                let members = &group.members;
                let members_checked = group.members_checked;
                let members_error = group.members_error.as_deref();
                let outbound = group.outbound;
                if show_tak_group_card(
                    ui,
                    theme,
                    TakGroupCardState {
                        server_id: &server.id,
                        server_name: &server.name,
                        group_name: &group.name,
                        enabled: &mut group.active_outbound,
                        toggle_available: outbound,
                        members_label: "Members",
                        members,
                        members_checked,
                        members_error,
                        runtime,
                    },
                ) {
                    group.active = group.active_inbound || group.active_outbound;
                    groups_changed = true;
                }
                ui.add_space(S8);
            }
            if groups_changed && runtime.set_tak_server_groups(&server.id, groups) {
                log::info!(
                    "TAK channel subscription update queued server={}",
                    server.id
                );
            }
        } else {
            ui.label(
                RichText::new(format!("{} · Connecting…", server.name))
                    .size(F9)
                    .color(theme.text_muted),
            );
            ui.add_space(S6);
        }

        // User-created GeoChat rooms are not TAK server subscriptions.
        let mut rooms = {
            let state = runtime.map_state();
            let chat = state.read().chat.clone();
            let chat = chat.read();
            chat.chats
                .keys()
                .filter_map(|uid| {
                    let (id, room) = parse_tak_server_group_chat_id(uid)?;
                    if id != server.id
                        || is_tak_broadcast_chatroom(room)
                        || status
                            .as_ref()
                            .is_some_and(|s| s.groups.groups.iter().any(|g| g.name == room))
                    {
                        return None;
                    }
                    Some((room.to_owned(), uid.clone(), chat.is_unread(uid)))
                })
                .collect::<Vec<_>>()
        };
        rooms.sort_unstable();
        for (room, uid, unread) in rooms {
            let label = format!("{} · GeoChat · {room}", server.name);
            if ui
                .button(if unread {
                    RichText::new(label).strong()
                } else {
                    RichText::new(label)
                })
                .clicked()
            {
                let _ = runtime.dispatcher().dispatch_chat(ChatInput::Open { uid });
            }
            ui.add_space(S8);
        }

        let broadcast_members = status.as_ref().map(|status| {
            status
                .groups
                .groups
                .iter()
                .find(|group| is_tak_broadcast_chatroom(&group.name))
                .map(|group| {
                    (
                        group.members.as_slice(),
                        group.members_checked,
                        group.members_error.as_deref(),
                        "Members",
                    )
                })
                .unwrap_or((
                    status.contacts.as_slice(),
                    status.contacts_checked,
                    status.contacts_error.as_deref(),
                    "TAK contacts",
                ))
        });
        let (members, members_checked, members_error, members_label) =
            broadcast_members.unwrap_or((&[], false, None, "TAK contacts"));
        if show_tak_group_card(
            ui,
            theme,
            TakGroupCardState {
                server_id: &server.id,
                server_name: &server.name,
                group_name: TAK_BROADCAST_CHATROOM,
                enabled: &mut server.tak_broadcast_chat_enabled,
                toggle_available: true,
                members_label,
                members,
                members_checked,
                members_error,
                runtime,
            },
        ) {
            profile_changed = true;
        }
        ui.add_space(S8);
    }
    profile_changed
}

struct TakGroupCardState<'a> {
    server_id: &'a str,
    server_name: &'a str,
    group_name: &'a str,
    enabled: &'a mut bool,
    toggle_available: bool,
    members_label: &'a str,
    members: &'a [TakServerContact],
    members_checked: bool,
    members_error: Option<&'a str>,
    runtime: &'a UiRuntime,
}

fn show_tak_group_card(ui: &mut Ui, theme: UiTheme, state: TakGroupCardState<'_>) -> bool {
    let TakGroupCardState {
        server_id,
        server_name,
        group_name,
        enabled,
        toggle_available,
        members_label,
        members,
        members_checked,
        members_error,
        runtime,
    } = state;
    let mut changed = false;
    let fill = if *enabled {
        theme.group_row_active
    } else {
        theme.card
    };
    let stroke = if *enabled {
        theme.group_row_active_border
    } else {
        theme.border
    };
    let expanded_id = Id::unique(("tak_group_members", server_id, group_name));
    let mut expanded = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(expanded_id).unwrap_or(false));

    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(SW, stroke))
        .corner_radius(R10)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(group_name)
                                .size(FM)
                                .strong()
                                .color(theme.text),
                        );
                        Frame::new()
                            .fill(theme.primary_soft)
                            .corner_radius(R4)
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(RichText::new("ATAK").size(F8).color(theme.primary_text));
                            });
                    });
                    ui.label(
                        RichText::new(if members_checked {
                            format!("{server_name} · {} {}", members.len(), members_label)
                        } else {
                            server_name.to_owned()
                        })
                        .size(FS)
                        .color(theme.text_muted),
                    );
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (_, members_rect) = ui.allocate_space(vec2(36.0, 36.0));
                    if ComponentButtons::button_response(
                        ui,
                        ButtonSpec {
                            rect: members_rect,
                            theme,
                            label: "",
                            id: expanded_id.with("toggle"),
                            variant: if expanded {
                                ButtonVariant::Selected
                            } else {
                                ButtonVariant::Secondary
                            },
                            content: ButtonContent::IconOnly(UiIcon::Users),
                            enabled: true,
                        },
                    )
                    .on_hover_text("TAK server contacts")
                    .clicked()
                    {
                        expanded = !expanded;
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(expanded_id, expanded));
                    }
                    ui.add_space(S4);

                    let (_, chat_rect) = ui.allocate_space(vec2(36.0, 36.0));
                    if ComponentButtons::button_response(
                        ui,
                        ButtonSpec {
                            rect: chat_rect,
                            theme,
                            label: "",
                            id: expanded_id.with("chat"),
                            variant: ButtonVariant::Secondary,
                            content: ButtonContent::IconOnly(UiIcon::Chat),
                            enabled: true,
                        },
                    )
                    .on_hover_text("Group chat")
                    .clicked()
                    {
                        let _ = runtime.dispatcher().dispatch_chat(ChatInput::Open {
                            uid: tak_server_group_chat_id(server_id, group_name),
                        });
                    }
                    ui.add_space(S4);

                    let (_, toggle_rect) = ui.allocate_space(vec2(44.0, 24.0));
                    if ComponentButtons::toggle(
                        ui,
                        toggle_rect,
                        theme,
                        *enabled,
                        expanded_id.with("enabled"),
                        toggle_available,
                    ) {
                        *enabled = !*enabled;
                        changed = true;
                    }
                });
            });

            if expanded {
                ui.add_space(S8);
                ui.separator();
                ui.add_space(S6);
                if members_checked {
                    ui.label(
                        RichText::new(format!("{members_label} ({})", members.len()))
                            .size(F8)
                            .color(theme.text_muted),
                    );
                    for contact in members {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&contact.callsign).size(F9).color(theme.text));
                            if let Some(platform) = &contact.platform {
                                ui.label(RichText::new(platform).size(F8).color(theme.text_muted));
                            }
                            if ComponentButtons::action_button(
                                ui,
                                ActionButtonSpec {
                                    theme,
                                    label: "Chat",
                                    id: Id::unique(("tak_contact_chat", server_id, &contact.uid)),
                                    variant: ButtonVariant::Secondary,
                                    content: ButtonContent::IconLeading(UiIcon::Chat),
                                    size: ButtonSize::Compact,
                                    enabled: true,
                                },
                            ) {
                                let _ = runtime.dispatcher().dispatch_chat(ChatInput::Open {
                                    uid: tak_server_contact_chat_id(server_id, &contact.uid),
                                });
                            }
                        });
                    }
                } else if let Some(error) = members_error {
                    ui.label(RichText::new(error).size(F8).color(theme.danger));
                } else {
                    ui.label(
                        RichText::new("Loading members…")
                            .size(F8)
                            .color(theme.text_muted),
                    );
                }
            }
        });
    changed
}
