use crate::ui::components::tokens::*;

mod controls;
mod members;

use crate::ui::{
    components::{
        BulkAction, ButtonContent, ButtonVariant, ComponentButtons, ComponentDisplay,
        ComponentIcons, ComponentInputs, ComponentLayout, ComponentPanelControls,
        EmptyStateContent, PanelControlItem, PanelShell, TextInputSpec, UiIcon, UiTheme,
    },
    state::UiStateHandle,
    toast::{Toast, Toasts},
    widgets::{Confirmation, ConfirmationResult},
};
use controls::*;
use eframe::egui::{
    Align2, Color32, FontId, Id, Key, Modifiers, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use felrax_core::group::{GROUP_NAME_MAX_CHARS, GroupId};
use felrax_core::profile::{LocalProfile, ProfileStoreHandle};
use members::*;
use std::{cell::Cell, collections::BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupRowAction {
    Delete,
    SelectForDelete(bool),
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
    delete_mode: bool,
    selected_for_delete: BTreeSet<String>,
    new_group_member_ids: BTreeSet<String>,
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
            delete_mode: false,
            selected_for_delete: BTreeSet::new(),
            new_group_member_ids: BTreeSet::new(),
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
        let delete_mode = Cell::new(self.delete_mode);
        let delete_available = self.tab == GroupTab::List && self.member_group_id.is_none();
        let response = PanelShell::new("groups_panel")
            .title("Groups")
            .subtitle(subtitle)
            .icon(UiIcon::Users)
            .show_with_header_actions(
                ui,
                |ui, theme| {
                    if delete_available
                        && ComponentPanelControls::button(
                            ui,
                            theme,
                            "groups_delete_mode",
                            UiIcon::Trash,
                            delete_mode.get(),
                            if delete_mode.get() {
                                "Cancel group selection"
                            } else {
                                "Select groups to delete"
                            },
                        )
                    {
                        delete_mode.set(!delete_mode.get());
                    }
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
                    if self.delete_mode && !delete_mode.get() {
                        self.selected_for_delete.clear();
                    }
                    self.delete_mode = delete_mode.get();
                    self.tab = tab.get();
                    if self.tab == GroupTab::Add {
                        self.member_group_id = None;
                        self.delete_mode = false;
                        self.selected_for_delete.clear();
                    }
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
                let mut profile_changed = false;
                match action {
                    MemberViewAction::Back => self.member_group_id = None,
                    MemberViewAction::Remove(device_id) => {
                        match felrax_core::group::mls::prepare_remove_member(
                            stored_identity,
                            group.id,
                            &device_id,
                        ) {
                            Ok(bundle) => {
                                profile_changed = true;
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
                if profile_changed {
                    self.profile_store.save();
                }
                return;
            }
            self.member_group_id = None;
        }

        let invites = felrax_core::group::discovery::pending_inbound_invites();
        if !invites.is_empty() {
            ComponentLayout::section_title(ui, theme, "INVITATIONS");
            ui.add_space(S8);
            for invite in &invites {
                let inviter_name = invite
                    .members
                    .get(&invite.sender_device_id)
                    .or_else(|| invite.members.get(&invite.owner_device_id))
                    .map(|member| member.display_name.clone())
                    .unwrap_or_else(|| short_device_id(&invite.owner_device_id));
                let result = invitation_card(
                    ui,
                    theme,
                    &invite.group_name,
                    &inviter_name,
                    &invite.request_id,
                );
                match result {
                    Some(true) => {
                        match felrax_core::group::mls::join_group(stored_identity, &invite.welcome)
                        {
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
                                felrax_core::group::discovery::publish_invite_decision(
                                    &identity,
                                    &invite.invite_id,
                                    invite.group_id,
                                    true,
                                    felrax_core::time::now_ts().seconds.max(0) as u64,
                                );
                                changed = true;
                                self.tab = GroupTab::List;
                            }
                            Ok(_) => {
                                self.join_error = Some("MLS invite Group ID mismatch".to_owned())
                            }
                            Err(error) => {
                                self.join_error = Some(format!("Unable to join MLS group: {error}"))
                            }
                        }
                    }
                    Some(false) => {
                        felrax_core::group::discovery::publish_invite_decision(
                            &identity,
                            &invite.invite_id,
                            invite.group_id,
                            false,
                            felrax_core::time::now_ts().seconds.max(0) as u64,
                        );
                        felrax_core::group::discovery::take_inbound_invite(&invite.request_id);
                    }
                    None => {}
                }
            }
            ui.add_space(S8);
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

            if new_name.chars().count() > GROUP_NAME_MAX_CHARS {
                new_name = new_name.chars().take(GROUP_NAME_MAX_CHARS).collect();
                ui.ctx()
                    .data_mut(|data| data.insert_temp(new_name_id, new_name.clone()));
            }
            let trimmed = new_name.trim().to_owned();

            let name_taken = groups
                .entries
                .keys()
                .any(|name| name.eq_ignore_ascii_case(&trimmed));

            let name_valid = !trimmed.is_empty()
                && trimmed.chars().count() <= GROUP_NAME_MAX_CHARS
                && !name_taken;

            if name_taken {
                ui.add_space(S4);

                ui.label(
                    RichText::new("A group with this name already exists.")
                        .size(F11)
                        .color(theme.danger),
                );
            }

            ui.add_space(S4);
            ui.label(
                RichText::new(format!(
                    "{} / {GROUP_NAME_MAX_CHARS} characters",
                    trimmed.chars().count()
                ))
                .size(F10)
                .color(theme.text_muted),
            );

            ui.add_space(S6);
            ui.label(
                RichText::new(
                    "Felrax generates and stores the encryption credentials automatically.",
                )
                .size(11.0)
                .color(theme.text_muted),
            );

            ui.add_space(S16);
            ComponentLayout::section_title(ui, theme, "ADD MEMBERS (OPTIONAL)");
            ui.add_space(S8);

            let now = felrax_core::time::now_ts().seconds.max(0) as u64;
            let available_devices = felrax_core::group::discovery::visible(now)
                .into_iter()
                .filter(|device| device.device_id != identity.device_id())
                .collect::<Vec<_>>();
            let available_ids = available_devices
                .iter()
                .map(|device| device.device_id.as_str())
                .collect::<BTreeSet<_>>();
            self.new_group_member_ids
                .retain(|device_id| available_ids.contains(device_id.as_str()));

            if available_devices.is_empty() {
                ui.label(
                    RichText::new("No discovered devices are currently available.")
                        .size(FS)
                        .color(theme.text_muted),
                );
            } else {
                for device in &available_devices {
                    let selected = self.new_group_member_ids.contains(&device.device_id);
                    if selectable_discovered_device_row(ui, theme, device, selected) {
                        if selected {
                            self.new_group_member_ids.remove(&device.device_id);
                        } else {
                            self.new_group_member_ids.insert(device.device_id.clone());
                        }
                    }
                    ui.add_space(S6);
                }
            }

            ui.add_space(S10);

            let can_add = name_valid;

            if create_group_button(ui, theme, can_add)
                || ui.input(|input| {
                    input.key_pressed(Key::Enter) && input.modifiers == Modifiers::NONE && can_add
                })
            {
                let selected_devices = available_devices
                    .into_iter()
                    .filter(|device| self.new_group_member_ids.contains(&device.device_id))
                    .collect::<Vec<_>>();
                let group_id = match groups.add(&trimmed, stored_identity) {
                    Ok(group_id) => group_id,
                    Err(error) => {
                        self.join_error = Some(format!("Unable to create MLS group: {error}"));
                        return;
                    }
                };

                for device in selected_devices {
                    felrax_core::group::discovery::begin_key_package_request(
                        stored_identity,
                        device,
                        group_id,
                        felrax_core::time::now_ts().seconds.max(0) as u64,
                    );
                }

                new_name.clear();
                self.new_group_member_ids.clear();
                ui.ctx()
                    .data_mut(|data| data.insert_temp(new_name_id, new_name));

                self.tab = GroupTab::List;
                self.member_group_id = Some(group_id);
                changed = true;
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

            if self.delete_mode {
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Select groups · {} selected",
                            self.selected_for_delete.len()
                        ))
                        .size(FS)
                        .color(theme.text_muted),
                    );
                    ui.add_space(S6);
                    let all_selected = self.selected_for_delete.len() == group_count;
                    if ComponentButtons::select_all_button(
                        ui,
                        theme,
                        all_selected,
                        group_count,
                        Id::new("groups_select_all"),
                    ) {
                        if all_selected {
                            self.selected_for_delete.clear();
                        } else {
                            self.selected_for_delete = groups.entries.keys().cloned().collect();
                        }
                    }
                });
                ui.add_space(S8);
            }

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
                    self.delete_mode,
                    self.selected_for_delete.contains(&name),
                ) {
                    match action {
                        GroupRowAction::Delete => {
                            if !is_public {
                                self.pending_delete = Some(name.clone());
                            }
                        }
                        GroupRowAction::SelectForDelete(selected) => {
                            if selected {
                                self.selected_for_delete.insert(name.clone());
                            } else {
                                self.selected_for_delete.remove(&name);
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

            if self.delete_mode {
                match ComponentButtons::bulk_action_row(
                    ui,
                    theme,
                    self.selected_for_delete.len(),
                    Id::new("groups_bulk"),
                ) {
                    BulkAction::Cancel => {
                        self.delete_mode = false;
                        self.selected_for_delete.clear();
                    }
                    BulkAction::Delete => {
                        self.pending_delete = Some("\0bulk".to_owned());
                    }
                    BulkAction::None => {}
                }
            }

            if let Some(name) = self.pending_delete.clone() {
                let bulk = name == "\0bulk";
                match (Confirmation {
                    id: "delete_group_confirmation",
                    title: if bulk { "Delete selected groups?" } else { "Delete group?" },
                    message: "This removes the selected group credentials from this device. Objects already sent to the groups are not deleted.",
                    confirm_label: if bulk { "Delete selected" } else { "Delete group" },
                    destructive: true,
                })
                .show(ui.ctx())
                {
                    Some(ConfirmationResult::Confirmed) => {
                        if bulk {
                            for selected in std::mem::take(&mut self.selected_for_delete) {
                                groups.remove(&selected);
                            }
                            self.delete_mode = false;
                            changed = true;
                        } else {
                            to_delete = Some(name);
                        }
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
