use super::{
    GroupRowAction, back_to_groups_link,
    controls::{GroupHeader, group_header, rect_icon_button},
    members::{member_card, members_header},
};
use crate::{
    ui::{
        components::{
            ComponentLayout, UiIcon, UiTheme,
            tokens::{F8, F9, FM, S6, S8, S12},
        },
        widgets::{Confirmation, ConfirmationResult},
    },
    ui_runtime::UiRuntime,
};
use eframe::egui::{Align2, FontId, Id, Rect, RichText, Ui, pos2, vec2};
use felrax_core::{
    map::ChatInput,
    profile::{TakServer, TakServerContact},
    tak::{
        TAK_BROADCAST_CHATROOM, is_tak_broadcast_chatroom, parse_tak_server_group_chat_id,
        tak_server_contact_chat_id, tak_server_group_chat_id,
    },
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct TakGroupView {
    pub(super) members: Option<String>,
    pub(super) chat: Option<String>,
    pending: Option<String>,
    notify: bool,
    recipients: Vec<String>,
}

pub(super) fn show_tak_virtual_groups(
    ui: &mut Ui,
    theme: UiTheme,
    runtime: &UiRuntime,
    servers: &[TakServer],
    (own_uid, callsign): (&str, &str),
    view: &mut TakGroupView,
) {
    if !servers.iter().any(|server| server.enabled) {
        return;
    }

    ui.add_space(S12);
    ComponentLayout::section_title(ui, theme, "ATAK GROUPS");
    ui.add_space(S8);

    let mut pending = view.pending.take();
    for server in servers.iter().filter(|server| server.enabled) {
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
                let uid = tak_server_group_chat_id(&server.id, &group.name);
                let subtitle = format!("{} · {} members", server.name, group.members.len());
                if let Some(enabled) = row(
                    ui,
                    theme,
                    runtime,
                    view,
                    GroupHeader {
                        group_id: Id::unique(&uid),
                        name: &group.name,
                        subtitle: &subtitle,
                        enabled: group.active_outbound,
                        toggle: Some(group.outbound),
                        show_members: true,
                        removable: false,
                        has_unread_chat: false,
                        delete_mode: false,
                        selected_for_delete: false,
                        height: 54.0,
                    },
                    &uid,
                ) {
                    group.active_outbound = enabled;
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
                    if chat.tak_room_hidden(uid)
                        || chat.tak_room_removed(uid)
                        || id != server.id
                        || is_tak_broadcast_chatroom(room)
                        || status
                            .as_ref()
                            .is_some_and(|s| s.groups.groups.iter().any(|g| g.name == room))
                    {
                        return None;
                    }
                    Some((
                        room.to_owned(),
                        chat.is_unread(uid),
                        chat.tak_room_roster(uid),
                    ))
                })
                .collect::<Vec<_>>()
        };
        rooms.sort_unstable();
        for (room, unread, roster) in rooms {
            let uid = tak_server_group_chat_id(&server.id, &room);
            let subtitle = format!("{} · {} known members", server.name, roster.len());
            row(
                ui,
                theme,
                runtime,
                view,
                GroupHeader {
                    group_id: Id::unique(&uid),
                    name: &room,
                    subtitle: &subtitle,
                    enabled: true,
                    toggle: None,
                    show_members: true,
                    removable: true,
                    has_unread_chat: unread,
                    delete_mode: false,
                    selected_for_delete: false,
                    height: 54.0,
                },
                &uid,
            );
            if pending.as_ref() == Some(&uid) || view.pending.as_ref() == Some(&uid) {
                pending = None;
                let own = server
                    .tak_callsign
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or(callsign);
                let (recipients, missing) = if server.send_to_tak {
                    crate::ui::widgets::resolve_room(
                        &roster,
                        status.as_ref().map_or(&[], |s| s.contacts.as_slice()),
                        own_uid,
                        own,
                    )
                } else {
                    (vec![], 0)
                };
                if view.recipients != recipients {
                    view.notify = false;
                    view.recipients.clone_from(&recipients);
                }
                let mut message = format!(
                    "Remove “{room}” from {} on this device? Chat history is kept.",
                    server.name
                );
                if recipients.is_empty() {
                    view.notify = false;
                    message.push_str(" No recipients available for a leave notice.");
                } else {
                    if missing > 0 {
                        message.push_str(&format!(" {missing} unresolved."));
                    }
                    message.push_str(" A leave notice does not change the owner's roster.");
                }
                let result = Confirmation {
                    id: "geochat_remove",
                    title: "Remove group?",
                    message: &message,
                    confirm_label: "Remove",
                    destructive: true,
                }
                .show_with_options(ui.ctx(), |ui| {
                    if !recipients.is_empty() {
                        ui.add_space(S8);
                        ui.checkbox(&mut view.notify, "Notify members that I left");
                        if view.notify {
                            eframe::egui::ScrollArea::vertical()
                                .max_height(90.0)
                                .show(ui, |ui| {
                                    ui.label(format!("To {}", recipients.join(", ")));
                                });
                        }
                    }
                });
                view.pending = match result {
                    None => Some(uid),
                    Some(ConfirmationResult::Cancelled) => None,
                    Some(ConfirmationResult::Confirmed) => {
                        let _ = runtime.dispatcher().dispatch_chat(ChatInput::HideTakRoom {
                            uid,
                            notify: view.notify.then_some((roster, recipients)),
                        });
                        None
                    }
                };
            }
            ui.add_space(S8);
        }
        let uid = tak_server_group_chat_id(&server.id, TAK_BROADCAST_CHATROOM);
        row(
            ui,
            theme,
            runtime,
            view,
            GroupHeader {
                group_id: Id::unique(&uid),
                name: TAK_BROADCAST_CHATROOM,
                subtitle: &server.name,
                enabled: true,
                toggle: None,
                show_members: false,
                removable: false,
                has_unread_chat: false,
                delete_mode: false,
                selected_for_delete: false,
                height: 54.0,
            },
            &uid,
        );
        ui.add_space(S8);
    }
}

fn row(
    ui: &mut Ui,
    theme: UiTheme,
    runtime: &UiRuntime,
    view: &mut TakGroupView,
    header: GroupHeader<'_>,
    uid: &str,
) -> Option<bool> {
    let mut header = header;
    if !header.removable {
        header.has_unread_chat = runtime.map_state().read().chat.read().is_unread(uid);
    }
    let (_, action) = group_header(ui, theme, header);
    match action {
        Some(GroupRowAction::SetEnabled(value)) => return Some(value),
        Some(GroupRowAction::ShowChat) => {
            view.chat = Some(uid.to_owned());
        }
        Some(GroupRowAction::ShowMembers) => view.members = Some(uid.to_owned()),
        Some(GroupRowAction::Delete) => {
            view.pending = Some(uid.to_owned());
            view.notify = false;
        }
        _ => {}
    }
    None
}

pub(super) fn show_members(
    ui: &mut Ui,
    theme: UiTheme,
    runtime: &UiRuntime,
    servers: &[TakServer],
    uid: &str,
    (own_uid, callsign): (&str, &str),
) -> bool {
    if back_to_groups_link(ui, theme, "tak_members") {
        return false;
    }
    let Some((id, name)) = parse_tak_server_group_chat_id(uid) else {
        return false;
    };
    if is_tak_broadcast_chatroom(name) {
        return false;
    }
    let Some(server) = servers.iter().find(|s| s.enabled && s.id == id) else {
        return false;
    };
    let own = server
        .tak_callsign
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or(callsign);
    let status = runtime.tak_server_status(id).unwrap_or_default();
    let mut members = if let Some(group) = status.groups.groups.iter().find(|g| g.name == name) {
        if !group.members_checked {
            ui.label(group.members_error.as_deref().unwrap_or("Loading members…"));
            return true;
        }
        group.members.clone()
    } else {
        let state = runtime.map_state();
        let state = state.read();
        let chat = state.chat.read();
        if chat.tak_room_removed(uid) || chat.tak_room_hidden(uid) || !chat.chats.contains_key(uid)
        {
            return false;
        }
        room_contacts(chat.tak_room_roster(uid), &status.contacts)
    };
    members.sort_by_cached_key(|c| c.callsign.to_lowercase());
    members_header(ui, theme, Id::unique(uid), name, members.len());
    if members.is_empty() {
        ui.label("No known members");
    }
    for contact in members {
        let label = if contact.callsign.is_empty() {
            &contact.uid
        } else {
            &contact.callsign
        };
        let rect = member_card(ui, theme, label);
        let is_self = contact.uid == own_uid || label.eq_ignore_ascii_case(own);
        let button =
            Rect::from_center_size(pos2(rect.right() - 26.0, rect.center().y), vec2(36.0, 36.0));
        let text = Rect::from_min_max(
            pos2(rect.left() + 52.0, rect.top()),
            pos2(button.left() - S8, rect.bottom()),
        );
        let painter = ui.painter().with_clip_rect(text);
        painter.text(
            pos2(text.left(), rect.top() + 21.0),
            Align2::LEFT_CENTER,
            felrax_core::text::ellipsize(label, ((text.width() / 7.5) as usize).max(2)),
            FontId::proportional(FM),
            theme.text,
        );
        painter.text(
            pos2(text.left(), rect.top() + 43.0),
            Align2::LEFT_CENTER,
            if is_self {
                "This device"
            } else {
                contact.platform.as_deref().unwrap_or(&server.name)
            },
            FontId::proportional(F9),
            theme.text_muted,
        );
        if !is_self
            && rect_icon_button(
                ui,
                theme,
                Id::unique(("tak_contact_chat", uid, &contact.uid)),
                button,
                UiIcon::Chat,
                false,
                "Chat",
            )
        {
            let _ = runtime.dispatcher().dispatch_chat(ChatInput::Open {
                uid: tak_server_contact_chat_id(id, &contact.uid),
            });
        }
        ui.add_space(S6);
    }
    true
}

fn room_contacts(
    roster: BTreeMap<String, String>,
    contacts: &[TakServerContact],
) -> Vec<TakServerContact> {
    roster
        .into_iter()
        .map(|(uid, callsign)| {
            contacts
                .iter()
                .find(|c| c.uid == uid)
                .cloned()
                .unwrap_or_else(|| TakServerContact {
                    uid,
                    callsign,
                    ..Default::default()
                })
        })
        .collect()
}
