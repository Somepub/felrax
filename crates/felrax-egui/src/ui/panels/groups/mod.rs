use crate::ui::components::tokens::*;

mod controls;
mod members;

use crate::ui::{
    components::{
        ComponentDisplay, ComponentIcons, ComponentInputs, ComponentLayout, ComponentPanelControls,
        EmptyStateContent, PanelControlItem, PanelShell, TextInputSpec, UiIcon, UiTheme,
    },
    state::UiStateHandle,
    toast::Toast,
    widgets::{Confirmation, ConfirmationResult},
};
use controls::*;
use eframe::egui::{
    Align2, Button, Color32, FontId, Frame, Id, Key, Margin, Modifiers, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, pos2, vec2,
};
use egui_toast::Toasts;
use felrax_core::group::GroupId;
use felrax_core::profile::{LocalProfile, ProfileStoreHandle};
use members::*;
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupRowAction {
    Delete,
    SetReceive(bool),
    SetSend(bool),
    SetEnabled(bool),
    SetAutoSend(bool),
    SetLocationSend(bool),
    ShowMembers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum GroupTab {
    List,
    Add,
}

impl GroupTab {
    const CONTROLS: [PanelControlItem<Self>; 2] = [
        PanelControlItem {
            value: Self::List,
            icon: UiIcon::Users,
            label: "List",
        },
        PanelControlItem {
            value: Self::Add,
            icon: UiIcon::Plus,
            label: "Add",
        },
    ];
}

pub struct GroupsPanel {
    menu_state: UiStateHandle,
    profile_store: ProfileStoreHandle,
    member_group_id: Option<GroupId>,
    join_error: Option<String>,
    pending_delete: Option<String>,
    tab: GroupTab,
}

impl GroupsPanel {
    pub fn new(menu_state: UiStateHandle, profile_store: ProfileStoreHandle) -> Self {
        Self {
            menu_state,
            profile_store,
            member_group_id: None,
            join_error: None,
            pending_delete: None,
            tab: GroupTab::List,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, toasts: &mut Toasts) {
        if !self.menu_state.read().show_groups {
            return;
        }

        let group_count = {
            let profile = self.profile_store.profile();
            profile.read().groups.entries.len()
        };

        let subtitle = format!(
            "{group_count} {}",
            if group_count == 1 { "group" } else { "groups" }
        );

        let tab = Cell::new(self.tab);
        let response = PanelShell::new("groups_panel")
            .title("Groups")
            .subtitle(subtitle)
            .icon(UiIcon::Users)
            .show_with_header_actions(
                ui,
                |ui, theme| {
                    let mut selected = tab.get();
                    ComponentPanelControls::selection(
                        ui,
                        theme,
                        "groups_panel_tab",
                        &mut selected,
                        &GroupTab::CONTROLS,
                    );
                    tab.set(selected);
                },
                |ui, theme| {
                    self.tab = tab.get();
                    self.show_body(ui, theme, toasts);
                },
            );

        if response.close_clicked {
            self.menu_state.write().show_groups = false;
        }
    }

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme, toasts: &mut Toasts) {
        let mut changed = false;

        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();
        let LocalProfile {
            identity: stored_identity,
            groups,
            ..
        } = &mut *profile;
        let identity = stored_identity.clone();

        if let Some(group_id) = self.member_group_id {
            if let Some(group) = groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
            {
                let local_device_id = identity.device_id().to_owned();
                let action = show_members_view(ui, theme, group, &local_device_id);
                match action {
                    MemberViewAction::Back => self.member_group_id = None,
                    MemberViewAction::SetRole(device_id, role) => {
                        let role = match role {
                            felrax_core::group::MemberRole::Admin => {
                                felrax_core::felrax_message::GroupMemberRole::GroupAdmin
                            }
                            felrax_core::group::MemberRole::Observer => {
                                felrax_core::felrax_message::GroupMemberRole::GroupObserver
                            }
                            _ => felrax_core::felrax_message::GroupMemberRole::GroupMember,
                        };
                        let command = felrax_core::felrax_message::Command {
                            cmd: Some(
                                felrax_core::felrax_message::command::Cmd::SetGroupMemberRole(
                                    felrax_core::felrax_message::SetGroupMemberRole {
                                        device_id,
                                        role: role as i32,
                                    },
                                ),
                            ),
                        };
                        let group_id = group.id;
                        drop(profile);
                        if let Err(error) = felrax_core::network::publish_group_command(
                            &self.profile_store,
                            group_id,
                            command,
                        ) {
                            log::warn!("Unable to publish group member role: {error}");
                        }
                        self.profile_store.save();
                        return;
                    }
                    MemberViewAction::Remove(device_id) => {
                        match felrax_core::group::mls::prepare_remove_member(
                            stored_identity,
                            group.id,
                            &device_id,
                        ) {
                            Ok(bundle) => {
                                felrax_core::network::publish(
                                    felrax_core::envelope::EnvelopeBuilder::mls(
                                        group.id,
                                        felrax_core::felrax_message::MlsMessageKind::MlsCommit,
                                        bundle.epoch,
                                        bundle.commit,
                                    ),
                                );
                            }
                            Err(error) => log::warn!("Unable to remove MLS group member: {error}"),
                        }
                    }
                    MemberViewAction::Invite(device) => {
                        felrax_core::group::discovery::begin_key_package_request(
                            stored_identity,
                            device.clone(),
                            group.id,
                            felrax_core::time::now_ts().seconds.max(0) as u64,
                        );
                        toasts.add(Toast::success(format!(
                            "Secure invite requested from {}",
                            device.display_name
                        )));
                    }
                    MemberViewAction::None => {}
                }
                drop(profile);
                self.profile_store.save();
                return;
            }
            self.member_group_id = None;
        }

        let invites = felrax_core::group::discovery::pending_inbound_invites();
        if !invites.is_empty() {
            ComponentLayout::section_title(ui, theme, "INVITATIONS");
        }
        for invite in invites {
            ui.add_space(S8);
            Frame::new()
                .fill(theme.card)
                .stroke(Stroke::new(SW, theme.border))
                .corner_radius(R8)
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(RichText::new(&invite.group_name).strong().color(theme.text));
                    ui.label(
                        RichText::new(format!(
                            "Invited by {}",
                            invite.owner_device_id.chars().take(12).collect::<String>()
                        ))
                        .size(FS)
                        .color(theme.text_muted),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Decline").clicked() {
                            felrax_core::group::discovery::take_inbound_invite(&invite.request_id);
                        }
                        if ui.button("Join").clicked() {
                            match felrax_core::group::mls::join_group(
                                stored_identity,
                                &invite.welcome,
                            ) {
                                Ok(state) if state.group_id == invite.group_id => {
                                    let group_id = groups.add_with_id(
                                        invite.group_id,
                                        invite.group_name.clone(),
                                        &identity,
                                    );
                                    if let Some(group) = groups
                                        .entries
                                        .values_mut()
                                        .find(|group| group.id == group_id)
                                    {
                                        group.key_epoch = state.epoch;
                                        group.owner_device_id.clone_from(&invite.owner_device_id);
                                        group.members.clone_from(&invite.members);
                                        group.add_or_update_member(
                                            felrax_core::group::GroupMember::from_identity(
                                                &identity,
                                                felrax_core::group::MemberRole::Member,
                                            ),
                                        );
                                    }
                                    felrax_core::group::discovery::take_inbound_invite(
                                        &invite.request_id,
                                    );
                                    changed = true;
                                    self.tab = GroupTab::List;
                                }
                                Ok(_) => {
                                    self.join_error =
                                        Some("MLS invite Group ID mismatch".to_owned())
                                }
                                Err(error) => {
                                    self.join_error =
                                        Some(format!("Unable to join MLS group: {error}"))
                                }
                            }
                        }
                    });
                });
        }
        if changed {
            drop(profile);
            self.profile_store.save();
            return;
        }

        if self.tab == GroupTab::Add {
            let new_name_id = Id::new("groups_panel_new_name");

            let mut new_name: String = ui
                .ctx()
                .data(|data| data.get_temp(new_name_id).unwrap_or_default());

            ComponentLayout::section_title(ui, theme, "NEW GROUP");

            if let Some(error) = self.join_error.as_deref() {
                ui.add_space(S6);
                ui.label(RichText::new(error).size(FS).color(theme.danger));
            }

            ui.add_space(S8);

            if ComponentInputs::text_input(
                ui,
                theme,
                TextInputSpec::text("new_group", "Group name..."),
                &mut new_name,
            ) {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(new_name_id, new_name.clone()));
            }

            let trimmed = new_name.trim().to_owned();

            let name_taken = groups
                .entries
                .keys()
                .any(|name| name.eq_ignore_ascii_case(&trimmed));

            let name_valid = !trimmed.is_empty() && !name_taken;

            if name_taken {
                ui.add_space(S4);

                ui.label(
                    RichText::new("A group with this name already exists.")
                        .size(11.0)
                        .color(theme.danger),
                );
            }

            ui.add_space(S6);
            ui.label(
                RichText::new(
                    "Felrax generates and stores the encryption credentials automatically.",
                )
                .size(11.0)
                .color(theme.text_muted),
            );

            ui.add_space(S14);

            let can_add = name_valid;

            if create_group_button(ui, theme, can_add)
                || ui.input(|input| {
                    input.key_pressed(Key::Enter) && input.modifiers == Modifiers::NONE && can_add
                })
            {
                let group_id = match groups.add(&trimmed, stored_identity) {
                    Ok(group_id) => group_id,
                    Err(error) => {
                        self.join_error = Some(format!("Unable to create MLS group: {error}"));
                        return;
                    }
                };

                new_name.clear();
                ui.ctx()
                    .data_mut(|data| data.insert_temp(new_name_id, new_name));

                self.tab = GroupTab::List;
                self.member_group_id = Some(group_id);
                changed = true;
            }

            ui.add_space(S8);
            ui.label(
                RichText::new(
                    "Create the group, then invite signed discovered devices from Members.",
                )
                .size(FS)
                .color(theme.text_muted),
            );

            if changed {
                drop(profile);
                self.profile_store.save();
            }
            return;
        }

        let mut names: Vec<String> = groups.entries.keys().cloned().collect();

        names.sort_by_key(|name| name.to_lowercase());

        if names.is_empty() {
            ComponentDisplay::empty_state(
                ui,
                theme,
                EmptyStateContent {
                    icon: UiIcon::Radio,
                    title: "Create a secure group to get started",
                    body: "PLI, markers, and drawings are exchanged only inside shared groups.",
                },
            );
        } else {
            let mut to_delete = None;
            let group_count = groups.entries.len();

            for name in names {
                let is_public = false;

                let Some(group) = groups.entries.get(&name) else {
                    continue;
                };

                if let Some(action) = group_row(
                    ui,
                    theme,
                    &name,
                    is_public,
                    group.receive,
                    group.send,
                    group.enabled,
                    group.auto_send,
                    group.location_send,
                    group_count,
                ) {
                    match action {
                        GroupRowAction::Delete => {
                            if !is_public {
                                self.pending_delete = Some(name.clone());
                            }
                        }
                        GroupRowAction::SetReceive(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.receive = value;
                                changed = true;
                            }
                        }
                        GroupRowAction::SetSend(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.send = value;
                                if !value && group_count > 1 {
                                    group.auto_send = false;
                                }
                                changed = true;
                            }
                        }
                        GroupRowAction::SetEnabled(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.enabled = value;
                                if !value && group_count > 1 {
                                    group.auto_send = false;
                                }
                                changed = true;
                            }
                        }
                        GroupRowAction::SetAutoSend(value) => {
                            let group_id = groups.entries.get(&name).map(|group| group.id);
                            if let Some(group_id) = group_id {
                                groups.set_auto_send(group_id, value);
                                changed = true;
                            }
                        }
                        GroupRowAction::SetLocationSend(value) => {
                            if let Some(group) = groups.entries.get_mut(&name) {
                                group.location_send = value;
                                changed = true;
                            }
                        }
                        GroupRowAction::ShowMembers => {
                            self.member_group_id = groups.entries.get(&name).map(|group| group.id);
                        }
                    }
                }

                ui.add_space(S8);
            }

            if let Some(name) = self.pending_delete.clone() {
                match (Confirmation {
                    id: "delete_group_confirmation",
                    title: "Delete group?",
                    message: "This removes the group credentials from this device. Objects already sent to the group are not deleted.",
                    confirm_label: "Delete group",
                    destructive: true,
                })
                .show(ui.ctx())
                {
                    Some(ConfirmationResult::Confirmed) => {
                        to_delete = Some(name);
                        self.pending_delete = None;
                    }
                    Some(ConfirmationResult::Cancelled) => self.pending_delete = None,
                    None => {}
                }
            }
            if let Some(name) = to_delete {
                groups.remove(&name);
                changed = true;
            }
        }

        if changed {
            drop(profile);
            self.profile_store.save();
        }
    }
}
