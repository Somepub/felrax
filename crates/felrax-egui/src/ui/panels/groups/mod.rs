use crate::ui::components::tokens::*;

mod controls;
mod export;
mod join;
mod members;

use crate::ui::{
    components::{
        ComponentDisplay, ComponentIcons, ComponentInputs, ComponentLayout, ComponentPanelControls,
        EmptyStateContent, PanelControlItem, PanelShell, TextInputSpec, UiIcon, UiTheme,
    },
    platform::invites as platform_invites,
    state::UiStateHandle,
    widgets::{Confirmation, ConfirmationResult},
};
use controls::*;
use eframe::egui::{
    Align, Align2, Color32, FontId, Frame, Id, Key, Margin, Modifiers, Rect, RichText, Sense,
    Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};
use export::*;
use felrax_core::group::GroupId;
use felrax_core::group::invite::{
    InviteCredentials, InviteError, InviteKind, decrypt_invite, encrypt_invite, invite_kind,
};
use felrax_core::profile::ProfileStoreHandle;
use join::*;
use members::*;
use std::cell::Cell;
use zeroize::{Zeroize, Zeroizing};

const MIN_PASSPHRASE_LENGTH: usize = 16;
const QR_INVITE_VALID_SECS: u64 = 10 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupRowAction {
    Delete,
    SetReceive(bool),
    SetSend(bool),
    SetEnabled(bool),
    SetAutoSend(bool),
    SetLocationSend(bool),
    ShowQr,
    ShowMembers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum JoinMode {
    Qr,
    File,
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
    qr_group_id: Option<GroupId>,
    member_group_id: Option<GroupId>,
    join_mode: Option<JoinMode>,
    join_payload: String,
    join_password: String,
    join_pin: String,
    join_error: Option<String>,
    pending_delete: Option<String>,
    tab: GroupTab,
}

impl Drop for GroupsPanel {
    fn drop(&mut self) {
        self.join_password.zeroize();
        self.join_pin.zeroize();
    }
}

impl GroupsPanel {
    pub fn new(menu_state: UiStateHandle, profile_store: ProfileStoreHandle) -> Self {
        Self {
            menu_state,
            profile_store,
            qr_group_id: None,
            member_group_id: None,
            join_mode: None,
            join_payload: String::new(),
            join_password: String::new(),
            join_pin: String::new(),
            join_error: None,
            pending_delete: None,
            tab: GroupTab::List,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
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
                    self.show_body(ui, theme);
                },
            );

        if response.close_clicked {
            self.menu_state.write().show_groups = false;
        }
    }

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let mut changed = false;

        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();
        let identity = profile.identity.clone();
        let groups = &mut profile.groups;

        if let Some(group_id) = self.qr_group_id {
            if let Some(group) = groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
            {
                let (back, credentials_changed) = show_qr_view(ui, theme, group);
                if credentials_changed {
                    self.qr_group_id = Some(group.id);
                    changed = true;
                }
                if back {
                    self.qr_group_id = None;
                }
                if changed {
                    drop(profile);
                    self.profile_store.save();
                }
                return;
            }
            self.qr_group_id = None;
        }

        if let Some(group_id) = self.member_group_id {
            if let Some(group) = groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
            {
                let local_device_id = identity.device_id().to_owned();
                if show_members_view(ui, theme, group, &local_device_id) {
                    self.member_group_id = None;
                }
                drop(profile);
                self.profile_store.save();
                return;
            }
            self.member_group_id = None;
        }

        if let Some(mode) = self.join_mode {
            let result = show_join_view(
                ui,
                theme,
                mode,
                &mut self.join_payload,
                &mut self.join_password,
                &mut self.join_pin,
                &mut self.join_error,
            );
            match result {
                JoinResult::Back => {
                    self.join_mode = None;
                    self.join_error = None;
                }
                JoinResult::Join {
                    name,
                    traffic_key,
                    key_epoch,
                    group_id,
                    owner_device_id,
                    members,
                    invite_id,
                } => {
                    let group_id = groups.add_with_id(group_id, name, &identity);
                    if let Some(group) = groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                    {
                        group.traffic_key = traffic_key;
                        group.key_epoch = key_epoch;
                        group.owner_device_id = owner_device_id;
                        group.members = members;
                        group.membership_invite_id = Some(invite_id);
                        group.add_or_update_member(felrax_core::group::GroupMember::from_identity(
                            &identity,
                            felrax_core::group::MemberRole::Member,
                        ));
                    }
                    self.join_mode = None;
                    self.join_payload.clear();
                    self.join_password.zeroize();
                    self.join_pin.zeroize();
                    self.join_error = None;
                    self.tab = GroupTab::List;
                    changed = true;
                }
                JoinResult::None => {}
            }
            if changed {
                drop(profile);
                self.profile_store.save();
            }
            return;
        }

        if self.tab == GroupTab::Add {
            let new_name_id = Id::new("groups_panel_new_name");

            let mut new_name: String = ui
                .ctx()
                .data(|data| data.get_temp(new_name_id).unwrap_or_default());

            ComponentLayout::section_title(ui, theme, "NEW GROUP");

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
                let group_id = groups.add(&trimmed, &identity);

                new_name.clear();
                ui.ctx()
                    .data_mut(|data| data.insert_temp(new_name_id, new_name));

                self.tab = GroupTab::List;
                self.qr_group_id = Some(group_id);
                changed = true;
            }

            ui.add_space(S8);
            ui.horizontal(|ui| {
                let has_camera = platform_invites::camera_available();
                let width = if has_camera {
                    ((ui.available_width() - S6) * 0.5).max(80.0)
                } else {
                    ui.available_width()
                };
                if has_camera
                    && secondary_action_button(ui, theme, width, UiIcon::QrCode, "Scan QR")
                {
                    match platform_invites::start_qr_scan() {
                        Ok(()) => {
                            self.join_mode = Some(JoinMode::Qr);
                            self.join_payload.clear();
                            self.join_password.zeroize();
                            self.join_pin.zeroize();
                            self.join_error = None;
                        }
                        Err(error) => self.join_error = Some(error),
                    }
                }
                if secondary_action_button(ui, theme, width, UiIcon::Upload, "Import file") {
                    self.join_mode = Some(JoinMode::File);
                    self.join_payload.clear();
                    self.join_password.zeroize();
                    self.join_pin.zeroize();
                    self.join_error = None;
                    match platform_invites::open_encfx_file() {
                        Ok(Some(contents)) => self.join_payload = contents,
                        Ok(None) => {}
                        Err(error) => self.join_error = Some(error),
                    }
                }
            });

            let pending_invites = felrax_core::group::discovery::pending_inbound_invites();
            if !pending_invites.is_empty() {
                ui.add_space(S12);
                ComponentLayout::section_title(ui, theme, "NEARBY INVITATIONS");
                ui.add_space(S6);
            }
            for invite in pending_invites {
                let now = felrax_core::time::now_ts().seconds.max(0) as u64;
                let decoded = felrax_core::group::invite::decrypt_direct_invite(
                    &invite.encrypted_invite,
                    &identity,
                    now,
                );
                ui.horizontal(|ui| {
                    let label = decoded.as_ref().map_or_else(
                        |_| "Invalid or expired nearby invitation".to_owned(),
                        |credentials| {
                            format!(
                                "Join {} · owner {}",
                                credentials.name,
                                credentials
                                    .owner_device_id
                                    .chars()
                                    .take(10)
                                    .collect::<String>()
                            )
                        },
                    );
                    ui.label(RichText::new(label).color(theme.text));
                    if ui
                        .add_enabled(decoded.is_ok(), eframe::egui::Button::new("Join"))
                        .clicked()
                        && felrax_core::group::discovery::take_inbound_invite(&invite.request_id)
                            .is_some()
                        && let Ok(credentials) = decoded
                    {
                        let group_id =
                            groups.add_with_id(credentials.group_id, credentials.name, &identity);
                        if let Some(group) = groups
                            .entries
                            .values_mut()
                            .find(|group| group.id == group_id)
                        {
                            group.traffic_key = credentials.traffic_key;
                            group.key_epoch = credentials.key_epoch;
                            group.owner_device_id = credentials.owner_device_id;
                            group.members = credentials.members;
                            group.membership_invite_id = Some(credentials.invite_id);
                            group.add_or_update_member(
                                felrax_core::group::GroupMember::from_identity(
                                    &identity,
                                    felrax_core::group::MemberRole::Member,
                                ),
                            );
                        }
                        self.tab = GroupTab::List;
                        changed = true;
                    }
                });
            }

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
                        GroupRowAction::ShowQr => {
                            self.qr_group_id = groups.entries.get(&name).map(|group| group.id);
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
