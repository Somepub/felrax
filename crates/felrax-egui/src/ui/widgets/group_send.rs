//! Group send handling for reusable UI widgets.

use crate::ui::components::{ActionButtonSpec, ButtonSpec};
use crate::ui::{
    components::{
        ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentDisplay,
        ComponentIcons, UiIcon, UiTheme,
        tokens::{F9, FM, FS, R4, R8, R10, R14, S4, S6, S8, S10, S12, S16, SW},
    },
    state::UiStateHandle,
};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{
    Align, Align2, Area, Color32, Frame, Id, Layout, Order, RichText, Sense, Stroke, StrokeKind,
    Ui, vec2,
};
use felrax_core::tak::{TAK_BROADCAST_GROUP, is_tak_broadcast_chatroom};
use felrax_core::text::ellipsize;
use felrax_core::ui_profile;
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::{Feature, feature::Geom},
    group::{Group, GroupId},
    map::{FeatureInput, MapStateHandle, TakDeliveryDestination},
    profile::ProfileStoreHandle,
};
use std::collections::HashSet;

#[derive(Default)]
pub struct GroupSendWidget {
    current: Option<Feature>,
    confirm_selection: bool,
    selected_groups: HashSet<GroupId>,
    selected_rooms: HashSet<(String, Vec<String>)>,
    selected_tak_destinations: HashSet<TakDeliveryDestination>,
}

impl GroupSendWidget {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        map_state: &MapStateHandle,
        profile_store: &ProfileStoreHandle,
        menu_state: &UiStateHandle,
        dispatcher: &DispatcherHandle,
        runtime: &UiRuntime,
    ) {
        if self.current.is_none() {
            let Some(state) = map_state.try_read() else {
                ui.ctx().request_repaint();
                return;
            };
            let Some(mut pending) = state.pending_feature_shares.try_write() else {
                ui.ctx().request_repaint();
                return;
            };
            let Some(mut confirmations) = state.confirmed_share_requests.try_write() else {
                ui.ctx().request_repaint();
                return;
            };
            self.current = pending.pop_front();
            self.confirm_selection = self
                .current
                .as_ref()
                .is_some_and(|feature| confirmations.remove(&feature.uid));
            drop(confirmations);
            drop(pending);
            self.selected_groups.clear();
            self.selected_tak_destinations.clear();
        }
        let Some(feature) = self.current.as_ref() else {
            return;
        };

        let theme = UiTheme::tactical_dark();
        let screen = ui.ctx().content_rect();
        let backdrop = ui.interact(
            screen,
            ui.scope_id().with("group_send_backdrop"),
            Sense::click(),
        );
        ui.painter().rect_filled(screen, 0.0, theme.modal_scrim);
        if backdrop.clicked() {
            self.close();
            return;
        }

        let (groups, tak_servers, local_uid, local_callsign) = {
            let profile = profile_store.profile();
            let Some(profile) = profile.try_read() else {
                ui.ctx().request_repaint();
                return;
            };
            let mut groups = profile.groups.entries.values().cloned().collect::<Vec<_>>();
            groups.sort_by_key(|a| a.name.to_lowercase());
            let mut tak_servers = profile
                .settings
                .tak_servers
                .iter()
                .filter(|server| server.enabled && server.send_to_tak)
                .cloned()
                .collect::<Vec<_>>();
            tak_servers.sort_by_key(|a| a.name.to_lowercase());
            (
                groups,
                tak_servers,
                profile.identity.uid.clone(),
                profile.identity.callsign.clone(),
            )
        };
        let tak_destinations = tak_servers
            .iter()
            .flat_map(|server| {
                let mut destinations = vec![(
                    TakDeliveryDestination {
                        server_id: server.id.clone(),
                        group_name: None,
                    },
                    server.name.clone(),
                )];
                destinations.extend(
                    runtime
                        .tak_server_group_status(&server.id)
                        .into_iter()
                        .flat_map(|status| status.groups.into_iter())
                        .filter(|group| {
                            group.outbound
                                && group.active_outbound
                                && !is_tak_broadcast_chatroom(&group.name)
                                && !group.name.eq_ignore_ascii_case(TAK_BROADCAST_GROUP)
                        })
                        .map(|group| {
                            (
                                TakDeliveryDestination {
                                    server_id: server.id.clone(),
                                    group_name: Some(group.name),
                                },
                                server.name.clone(),
                            )
                        })
                        .collect::<Vec<_>>(),
                );
                destinations
            })
            .collect::<Vec<_>>();
        let room_members = {
            let Some(state) = map_state.try_read() else {
                ui.ctx().request_repaint();
                return;
            };
            let Some(chat) = state.chat.try_read() else {
                ui.ctx().request_repaint();
                return;
            };
            chat.chats
                .keys()
                .filter_map(|uid| {
                    let (server, room) = felrax_core::tak::parse_tak_server_group_chat_id(uid)?;
                    if chat.tak_room_hidden(uid)
                        || chat.tak_room_removed(uid)
                        || is_tak_broadcast_chatroom(room)
                        || (chat
                            .tak_room_members
                            .get(uid)
                            .is_none_or(std::collections::BTreeMap::is_empty)
                            && tak_destinations.iter().any(|(d, _)| {
                                d.server_id == server && d.group_name.as_deref() == Some(room)
                            }))
                    {
                        return None;
                    }
                    Some((uid.clone(), chat.tak_room_roster(uid)))
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let mut rooms = Vec::new();
        for server in &tak_servers {
            let status = runtime.tak_server_status(&server.id).unwrap_or_default();
            let own = server
                .tak_callsign
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&local_callsign);
            let mut contacts = status.contacts;
            for contact in status.groups.groups.into_iter().flat_map(|g| g.members) {
                if !contacts.iter().any(|c| c.uid == contact.uid) {
                    contacts.push(contact);
                }
            }
            for (uid, members) in &room_members {
                let Some((id, room)) = felrax_core::tak::parse_tak_server_group_chat_id(uid) else {
                    continue;
                };
                if id != server.id {
                    continue;
                }
                let (names, missing) = resolve_room(members, &contacts, &local_uid, own);
                let mut label = format!("{} · GeoChat · {room}", server.name);
                if !names.is_empty() && members.len() <= 1 {
                    label = format!("{} only · {label}", names[0]);
                } else if members.is_empty() {
                    label.push_str(" · Waiting for a live member list");
                } else if missing > 0 {
                    label = format!("{missing} unresolved · {label} · listed recipients only");
                } else if names.is_empty() {
                    label.push_str(" · No other members");
                }
                if members.len() > 1 && !names.is_empty() {
                    label.push_str(&format!(" · {}", names.join(", ")));
                }
                rooms.push((uid.clone(), server.id.clone(), label, names));
            }
        }
        self.selected_rooms.retain(|(uid, names)| {
            rooms
                .iter()
                .any(|(key, _, _, current)| uid == key && names == current)
        });
        let mut directed = Vec::new();
        let sent_groups = {
            let Some(state) = map_state.try_read() else {
                ui.ctx().request_repaint();
                return;
            };
            let Some(object_info) = state.object_info.try_read() else {
                ui.ctx().request_repaint();
                return;
            };
            object_info
                .get(&feature.uid)
                .map(|info| info.groups.iter().copied().collect::<HashSet<_>>())
                .unwrap_or_default()
        };
        let object_label = feature_label(feature);
        let uid = feature.uid.clone();

        let default_group = if groups.len() == 1 {
            groups.first()
        } else {
            groups.iter().find(|group| group.enabled && group.auto_send)
        };
        if !self.confirm_selection
            && tak_destinations.is_empty()
            && let Some(group) = default_group
            && group_disabled_reason(group, sent_groups.contains(&group.id)).is_none()
        {
            dispatcher.dispatch_feature(FeatureInput::Share {
                uid,
                groups: vec![group.id],
                publication: None,
            });
            self.close();
            return;
        }

        let mut close = false;
        let mut send: Option<(Vec<GroupId>, Vec<TakDeliveryDestination>)> = None;
        let mut open_groups = false;

        Area::new(Id::unique("group_send_popup"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.set_width(360.0_f32.min((screen.width() - 24.0).max(240.0)));
                Frame::new()
                    .fill(theme.card)
                    .stroke(Stroke::new(SW, theme.border))
                    .corner_radius(R14)
                    .inner_margin(0.0)
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            header(ui, theme, object_label, &mut close);
                            ui.separator();
                            ui.add_space(S6);

                            if groups.is_empty() && tak_destinations.is_empty() {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(S16);
                                    ComponentIcons::paint(
                                        ui,
                                        ui.cursor().min + vec2(ui.available_width() * 0.5, 16.0),
                                        UiIcon::Send,
                                        theme.text_muted,
                                        28.0,
                                    );
                                    ui.add_space(38.0);
                                    ui.label(
                                        RichText::new("No active send destinations")
                                            .size(FM)
                                            .color(theme.text),
                                    );
                                    ui.label(
                                        RichText::new("Add a Felrax group or enable an outbound TAK channel.")
                                            .size(FS)
                                            .color(theme.text_muted),
                                    );
                                    ui.add_space(S12);
                                    if ComponentButtons::action_button(ui, ActionButtonSpec { theme, label: "Open Groups", id: Id::unique("group_send_open_groups"), variant: ButtonVariant::Secondary, content: ButtonContent::IconLeading(UiIcon::Users), size: ButtonSize::Regular, enabled: true }) {
                                        open_groups = true;
                                        close = true;
                                    }
                                    ui.add_space(S8);
                                    if action_button(
                                        ui,
                                        theme,
                                        "Keep internal",
                                        UiIcon::CloudOff,
                                        true,
                                        false,
                                    )
                                    .on_hover_text("Keep this object only on this device")
                                    .clicked()
                                    {
                                        close = true;
                                    }
                                    ui.add_space(S12);
                                });
                            } else {
                                let group_list_max_h = if ui_profile::compact_ui() {
                                    (screen.height() * 0.34).clamp(132.0, 280.0)
                                } else {
                                    (screen.height() * 0.48).clamp(176.0, 420.0)
                                };

                                eframe::egui::ScrollArea::vertical()
                                    .id_salt("group_send_destinations")
                                    .max_height(group_list_max_h)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        if !groups.is_empty() {
                                            destination_heading(ui, theme, "Felrax groups");
                                            for group in &groups {
                                                let disabled_reason = group_disabled_reason(
                                                    group,
                                                    sent_groups.contains(&group.id),
                                                );
                                                let can_send = disabled_reason.is_none();
                                                let active = self.selected_groups.contains(&group.id);
                                                let response = group_row(
                                                    ui,
                                                    theme,
                                                    group,
                                                    active,
                                                    disabled_reason,
                                                );
                                                if can_send && response.clicked()
                                                    && !self.selected_groups.insert(group.id) {
                                                        self.selected_groups.remove(&group.id);
                                                    }
                                            }
                                        }
                                        if !tak_servers.is_empty() {
                                            if !groups.is_empty() {
                                                ui.add_space(S8);
                                            }
                                            destination_heading(ui, theme, "TAK destinations");
                                            for (destination, server_name) in &tak_destinations {
                                                let active = self.selected_tak_destinations.contains(destination);
                                                let response = tak_destination_row(
                                                    ui,
                                                    theme,
                                                    destination,
                                                    server_name,
                                                    active,
                                                );
                                                if response.clicked()
                                                    && !self.selected_tak_destinations.insert(destination.clone()) {
                                                        self.selected_tak_destinations.remove(destination);
                                                    }
                                            }
                                            for (uid, _, label, names) in &rooms {
                                                let key = (uid.clone(), names.clone());
                                                let unavailable = names.is_empty();
                                                let title = label;
                                                let response = destination_row(ui, theme, ui.scope_id().with(("geochat",uid)), title, self.selected_rooms.contains(&key), unavailable.then_some("Waiting for GeoChat members and TAK contacts"));
                                                if !unavailable && response.clicked() && !self.selected_rooms.insert(key.clone()) {
                                                    self.selected_rooms.remove(&key);
                                                }
                                            }
                                            if tak_destinations.is_empty() {
                                                ui.label(
                                                    RichText::new("No outbound TAK destinations. Enable Send to server on a TAK server card.")
                                                        .size(F9)
                                                        .color(theme.text_muted),
                                                );
                                            }
                                        }
                                    });

                                ui.add_space(S8);
                                ui.separator();
                                ui.add_space(S10);
                                let selected_groups = self
                                    .selected_groups
                                    .iter()
                                    .filter(|id| {
                                        groups.iter().any(|group| {
                                            group.id == **id
                                                && group_disabled_reason(
                                                    group,
                                                    sent_groups.contains(id),
                                                )
                                                .is_none()
                                        })
                                    })
                                    .copied()
                                    .collect::<Vec<_>>();
                                let selected_destinations = self
                                    .selected_tak_destinations
                                    .iter()
                                    .filter(|destination| tak_destinations.iter().any(|(candidate, _)| candidate == *destination))
                                    .cloned()
                                    .collect::<Vec<_>>();
                                let selected_count = selected_groups.len() + selected_destinations.len() + self.selected_rooms.len();
                                let can_send_all = !tak_destinations.is_empty()
                                    || groups.iter().any(|group| {
                                        group_disabled_reason(
                                            group,
                                            sent_groups.contains(&group.id),
                                        )
                                        .is_none()
                                    });
                                if action_button(
                                    ui,
                                    theme,
                                    "Send to all groups",
                                    UiIcon::Users,
                                    can_send_all,
                                    false,
                                )
                                .clicked()
                                {
                                    let all_groups = groups
                                        .iter()
                                        .filter(|group| {
                                            group_disabled_reason(
                                                group,
                                                sent_groups.contains(&group.id),
                                            )
                                            .is_none()
                                        })
                                        .map(|group| group.id)
                                        .collect();
                                    let all_destinations = tak_destinations
                                        .iter()
                                        .map(|(destination, _)| destination.clone())
                                        .collect();
                                    send = Some((all_groups, all_destinations));
                                }
                                ui.add_space(S8);
                                let selected_label = if selected_count == 0 {
                                    "Choose destinations".to_owned()
                                } else {
                                    format!(
                                        "Send to {selected_count} destination{}",
                                        if selected_count == 1 { "" } else { "s" }
                                    )
                                };
                                if action_button(
                                    ui,
                                    theme,
                                    &selected_label,
                                    UiIcon::Send,
                                    selected_count > 0,
                                    true,
                                )
                                .clicked()
                                {
                                    directed = rooms.iter().filter(|(uid,_,_,names)| self.selected_rooms.contains(&(uid.clone(),names.clone()))).map(|(room_id,_,_,names)| (room_id.clone(),names.clone())).collect();
                                    send = Some((selected_groups, selected_destinations));
                                }
                                ui.add_space(S8);
                                if action_button(
                                    ui,
                                    theme,
                                    "Keep internal",
                                    UiIcon::CloudOff,
                                    true,
                                    false,
                                )
                                .on_hover_text("Keep this object only on this device")
                                .clicked()
                                {
                                    close = true;
                                }
                                ui.add_space(S10);
                            }
                        });
                    });
            });

        if open_groups {
            menu_state.write().show_groups = true;
        }
        if let Some((groups, tak_destinations)) = send {
            if !tak_destinations.is_empty() {
                log::info!(
                    "TAK send selected object={} destinations={} felrax_groups={}",
                    uid,
                    tak_destinations.len(),
                    groups.len()
                );
            }
            if !groups.is_empty() {
                dispatcher.dispatch_feature(FeatureInput::Share {
                    uid: uid.clone(),
                    groups,
                    publication: None,
                });
            }
            if !tak_destinations.is_empty() || !directed.is_empty() {
                dispatcher.dispatch_feature(FeatureInput::SendToTak {
                    uid,
                    destinations: tak_destinations,
                    geochat: directed,
                });
            }
            close = true;
        }
        if close {
            self.close();
        }
    }

    fn close(&mut self) {
        self.current = None;
        self.confirm_selection = false;
        self.selected_rooms.clear();
        self.selected_groups.clear();
        self.selected_tak_destinations.clear();
    }
}

fn group_row(
    ui: &mut Ui,
    theme: UiTheme,
    group: &Group,
    active: bool,
    disabled_reason: Option<&'static str>,
) -> eframe::egui::Response {
    let id = ui.scope_id().with(("group_send_name", group.id));
    destination_row(ui, theme, id, &group.name, active, disabled_reason)
}

pub(crate) fn resolve_room(
    members: &std::collections::BTreeMap<String, String>,
    contacts: &[felrax_core::profile::TakServerContact],
    local_uid: &str,
    own: &str,
) -> (Vec<String>, usize) {
    // Use current contacts first, and check cached names against both live
    // and saved identities before enabling a callsign-directed share.
    let lookup = |uid: &str, cached: &str| {
        contacts
            .iter()
            .find(|c| c.uid == uid)
            .map(|c| c.callsign.trim().to_owned())
            .unwrap_or_else(|| {
                if cached.eq_ignore_ascii_case(uid) {
                    String::new()
                } else {
                    cached.trim().to_owned()
                }
            })
    };
    let resolved = members
        .iter()
        .map(|(uid, cached)| (uid, lookup(uid, cached)))
        .collect::<Vec<_>>();
    let mut missing = 0;
    let mut names = Vec::new();
    for (uid, name) in &resolved {
        if *uid == local_uid || uid.eq_ignore_ascii_case(own) {
            continue;
        }
        if name.eq_ignore_ascii_case(own) {
            continue;
        }
        if name.is_empty()
            || is_tak_broadcast_chatroom(name)
            || contacts
                .iter()
                .any(|c| c.uid != **uid && c.callsign.trim().eq_ignore_ascii_case(name))
            || resolved
                .iter()
                .any(|(other, other_name)| other != uid && other_name.eq_ignore_ascii_case(name))
        {
            missing += 1;
            continue;
        }
        names.push(name.to_owned());
    }
    names.sort();
    names.dedup();
    (names, missing)
}

fn tak_destination_row(
    ui: &mut Ui,
    theme: UiTheme,
    destination: &TakDeliveryDestination,
    server_name: &str,
    active: bool,
) -> eframe::egui::Response {
    let id = ui.scope_id().with((
        "group_send_destination",
        &destination.server_id,
        destination.group_name.as_deref().unwrap_or("broadcast"),
    ));
    destination_row(
        ui,
        theme,
        id,
        &format!(
            "{server_name} · {}",
            destination.group_name.as_deref().unwrap_or("Broadcast")
        ),
        active,
        None,
    )
}

fn destination_row(
    ui: &mut Ui,
    theme: UiTheme,
    id: Id,
    name: &str,
    active: bool,
    disabled_reason: Option<&'static str>,
) -> eframe::egui::Response {
    let can_send = disabled_reason.is_none();
    let sense = if can_send {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (allocated_rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 44.0), sense);
    let rect = allocated_rect.shrink2(vec2(S8, 0.0));
    let fill = if active {
        theme.primary.gamma_multiply(0.14)
    } else if response.hovered() && can_send {
        theme.card_hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, R10, fill);

    let check_rect = eframe::egui::Rect::from_center_size(
        rect.left_center() + vec2(20.0, 0.0),
        vec2(19.0, 19.0),
    );
    ui.painter().rect_filled(
        check_rect,
        R4,
        if active {
            theme.primary
        } else {
            Color32::TRANSPARENT
        },
    );
    ui.painter().rect_stroke(
        check_rect,
        R4,
        Stroke::new(
            1.5_f32,
            if active {
                theme.primary
            } else if !can_send {
                theme.text_muted.gamma_multiply(0.35)
            } else {
                theme.border_active
            },
        ),
        StrokeKind::Inside,
    );
    if active {
        ComponentIcons::paint(
            ui,
            check_rect.center(),
            UiIcon::Check,
            theme.primary_text,
            12.0,
        );
    }

    let content_color = if can_send {
        if active { theme.primary } else { theme.text }
    } else {
        theme.text_muted.gamma_multiply(0.45)
    };
    let name_rect = eframe::egui::Rect::from_min_max(
        rect.left_top() + vec2(40.0, 0.0),
        rect.right_bottom() - vec2(12.0, 0.0),
    );
    let display_name = ellipsize(name, ((name_rect.width() / 7.5).floor() as usize).max(2));
    ui.painter().with_clip_rect(name_rect).text(
        rect.left_center() + vec2(40.0, 0.0),
        Align2::LEFT_CENTER,
        display_name,
        eframe::egui::FontId::proportional(FM),
        content_color,
    );
    ComponentDisplay::hover_or_tap_tooltip(ui, &response, id, name);

    if can_send {
        response
    } else {
        response.on_hover_text(disabled_reason.unwrap_or("This group is unavailable"))
    }
}

fn destination_heading(ui: &mut Ui, theme: UiTheme, label: &str) {
    ui.add_space(S6);
    ui.label(
        RichText::new(label)
            .size(FS)
            .strong()
            .color(theme.text_muted),
    );
    ui.add_space(S4);
}

fn group_disabled_reason(group: &Group, already_sent: bool) -> Option<&'static str> {
    if already_sent {
        Some("Already sent to this group")
    } else if !group.enabled {
        Some("This group is disabled")
    } else {
        None
    }
}

fn action_button(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    icon: UiIcon,
    enabled: bool,
    primary: bool,
) -> eframe::egui::Response {
    let (_, allocated_rect) = ui.allocate_space(vec2(ui.available_width(), 40.0));
    let rect = allocated_rect.shrink2(vec2(S10, 0.0));
    ComponentButtons::button_response(
        ui,
        ButtonSpec {
            rect,
            theme,
            label,
            id: ui.scope_id().with(("group_send_action", label)),
            variant: if primary {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Secondary
            },
            content: ButtonContent::IconLeading(icon),
            enabled,
        },
    )
}

fn header(ui: &mut Ui, theme: UiTheme, object_label: &str, close: &mut bool) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 54.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add_space(S12);
            let (icon_rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
            ui.painter()
                .rect_filled(icon_rect, R8, theme.primary.gamma_multiply(0.14));
            ComponentIcons::paint(ui, icon_rect.center(), UiIcon::Send, theme.primary, 16.0);
            ui.add_space(S10);
            ui.allocate_ui_with_layout(
                vec2((ui.available_width() - 38.0).max(100.0), 36.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.add_space(1.0);
                    ui.label(
                        RichText::new("Send map object")
                            .size(FM)
                            .strong()
                            .color(theme.text),
                    );
                    ui.label(RichText::new(object_label).size(FS).color(theme.text_muted));
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(S8);
                let (_, rect) = ui.allocate_space(vec2(28.0, 28.0));
                if ComponentButtons::button(
                    ui,
                    ButtonSpec {
                        rect,
                        theme,
                        label: "",
                        id: ui.scope_id().with("group_send_close"),
                        variant: ButtonVariant::Ghost,
                        content: ButtonContent::IconOnly(UiIcon::Close),
                        enabled: true,
                    },
                ) {
                    *close = true;
                }
            });
        },
    );
}

fn feature_label(feature: &Feature) -> &'static str {
    match feature.geom.as_ref() {
        Some(Geom::Dot(_)) => "Marker",
        Some(Geom::Milsymbol(_)) => "Military symbol",
        Some(Geom::PhosphorIcon(_)) => "Icon marker",
        Some(Geom::Image(_)) => "Image",
        Some(Geom::Milgraphic(_)) => "Military graphic",
        Some(Geom::Rectangle(_)) => "Rectangle",
        Some(Geom::Circle(_)) => "Circle",
        Some(Geom::Drawing(_)) => "Drawing",
        Some(Geom::Text(_)) => "Text",
        None => "Map object",
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_room;
    use felrax_core::profile::TakServerContact;

    #[test]
    fn takx_owner_can_receive_before_contact_refresh() {
        let roster = std::collections::BTreeMap::from([
            ("owner".into(), "LACTOSE".into()),
            ("self".into(), "MkLinux".into()),
        ]);
        let resolve = |contacts: &[TakServerContact]| {
            super::resolve_room(&roster, contacts, "self", "MkLinux")
        };
        assert_eq!(resolve(&[]), (vec!["LACTOSE".into()], 0));
        let current = TakServerContact {
            uid: "owner".into(),
            callsign: "New".into(),
            ..Default::default()
        };
        assert_eq!(resolve(&[current]), (vec!["New".into()], 0));
        let conflict = TakServerContact {
            uid: "different".into(),
            callsign: "LACTOSE".into(),
            ..Default::default()
        };
        assert_eq!(resolve(&[conflict]), (vec![], 1));
    }

    #[test]
    fn directed_rooms_exclude_self_and_require_unambiguous_contacts() {
        let contact = TakServerContact {
            uid: "other".into(),
            callsign: "Other".into(),
            groups: vec![],
            last_status: None,
            last_event_time: None,
            platform: None,
            version: None,
            device_type: None,
        };
        let members = [
            ("self".into(), String::new()),
            ("other".into(), String::new()),
        ]
        .into();
        let resolve =
            |contacts: &[TakServerContact]| resolve_room(&members, contacts, "self", "Local");
        assert_eq!(
            resolve(std::slice::from_ref(&contact)),
            (vec!["Other".to_owned()], 0)
        );
        assert_eq!(resolve(&[]), (vec![], 1));
        assert_eq!(
            resolve_room(
                &[
                    ("other".into(), String::new()),
                    ("unknown".into(), String::new())
                ]
                .into(),
                std::slice::from_ref(&contact),
                "self",
                "Local"
            ),
            (vec!["Other".into()], 1)
        );
        let duplicate = TakServerContact {
            uid: "another".into(),
            ..contact.clone()
        };
        assert_eq!(resolve(&[contact, duplicate]), (vec![], 1));
    }
}
