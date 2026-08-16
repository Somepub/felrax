use crate::ui::components::tokens::*;

mod controls;
mod export;
mod join;

use crate::ui::{
    components::{
        ComponentButtons, ComponentDisplay, ComponentIcons, ComponentInputs, ComponentLayout,
        ComponentPanelControls, EmptyStateContent, InputKind, InputWidth, PanelControlItem,
        PanelShell, TextInputSpec, UiIcon, UiTheme,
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
            if group_count == 1 {
                "channel"
            } else {
                "channels"
            }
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
                    passphrase,
                    traffic_key,
                    key_epoch,
                    pin,
                    group_id,
                } => {
                    let group_id = groups.add_with_id(group_id, name, passphrase);
                    if let Some(group) = groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                    {
                        group.pin = pin;
                        group.traffic_key = traffic_key;
                        group.key_epoch = key_epoch;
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
            let new_pass_id = Id::new("groups_panel_new_pass");
            let show_pass_id = Id::new("groups_panel_show_pass");

            let mut new_name: String = ui
                .ctx()
                .data(|data| data.get_temp(new_name_id).unwrap_or_default());

            let mut new_pass: Zeroizing<String> = ui.ctx().data_mut(|data| {
                if let Some(pass) = data.get_temp(new_pass_id) {
                    pass
                } else {
                    let pass = Zeroizing::new(generate_passphrase(24));
                    data.insert_temp(new_pass_id, pass.clone());
                    pass
                }
            });

            let mut show_pass: bool = ui
                .ctx()
                .data(|data| data.get_temp(show_pass_id).unwrap_or(false));

            ComponentLayout::section_title(ui, theme, "NEW CHANNEL");

            ui.add_space(S8);

            if ComponentInputs::text_input(
                ui,
                theme,
                TextInputSpec::text("new_channel", "Channel name..."),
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
                    RichText::new("A channel with this name already exists.")
                        .size(11.0)
                        .color(theme.danger),
                );
            }

            ui.add_space(S12);

            passphrase_label(ui, theme);

            ui.add_space(S8);

            passphrase_row(ui, theme, &mut new_pass, &mut show_pass);

            ui.ctx().data_mut(|data| {
                data.insert_temp(new_pass_id, new_pass.clone());
                data.insert_temp(show_pass_id, show_pass);
            });

            ui.add_space(S6);

            let pass_valid = new_pass.chars().count() >= MIN_PASSPHRASE_LENGTH;

            ui.label(
            RichText::new(if pass_valid {
                "A passphrase is generated for you — share it only with trusted devices.".to_owned()
            } else {
                format!(
                    "Passphrase must be at least {MIN_PASSPHRASE_LENGTH} characters ({}/{MIN_PASSPHRASE_LENGTH}).",
                    new_pass.chars().count()
                )
            })
            .size(11.0)
            .color(if pass_valid {
                theme.text_muted
            } else {
                theme.danger
            }),
        );

            ui.add_space(S14);

            let can_add = name_valid && pass_valid;

            if create_channel_button(ui, theme, can_add)
                || ui.input(|input| {
                    input.key_pressed(Key::Enter) && input.modifiers == Modifiers::NONE && can_add
                })
            {
                groups.add(&trimmed, &*new_pass);

                new_name.clear();
                new_pass = Zeroizing::new(generate_passphrase(24));
                show_pass = false;

                ui.ctx()
                    .data_mut(|data| data.insert_temp(new_name_id, new_name));

                ui.ctx()
                    .data_mut(|data| data.insert_temp(new_pass_id, new_pass));

                ui.ctx()
                    .data_mut(|data| data.insert_temp(show_pass_id, show_pass));

                self.tab = GroupTab::List;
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
                    title: "Create a secure channel to get started",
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
