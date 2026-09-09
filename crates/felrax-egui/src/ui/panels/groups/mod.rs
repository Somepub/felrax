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
use felrax_core::group::{
    GROUP_NAME_MAX_CHARS, GroupId, GroupProtocol, GroupProtocolConfig, discovery, display_group_id,
};
use felrax_core::plugin::PluginCommand;
use felrax_core::profile::{Groups, LocalProfile, ProfileStoreHandle};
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
    new_group_protocol: GroupProtocol,
    new_group_protocol_expanded: bool,
    tab: GroupTab,
}

impl GroupsPanel {
    pub fn new(menu_state: UiStateHandle, profile_store: ProfileStoreHandle) -> Self {
        let (default_protocol, protocols) = group_protocol_policy(&profile_store);
        Self {
            menu_state,
            profile_store,
            member_group_id: None,
            join_error: None,
            pending_delete: None,
            delete_mode: false,
            selected_for_delete: BTreeSet::new(),
            new_group_member_ids: BTreeSet::new(),
            new_group_protocol: default_protocol
                .or_else(|| protocols.first_enabled())
                .unwrap_or(GroupProtocol::Mls),
            new_group_protocol_expanded: false,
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
        let hosted_groups_before = self.profile_store.is_hosted_view().then(|| groups.clone());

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
                        if self.profile_store.is_hosted_view() {
                            self.profile_store.forward_hosted_command(
                                PluginCommand::RemoveGroupMember {
                                    id: display_group_id(group.id),
                                    device_id,
                                },
                            );
                            drop(profile);
                            return;
                        }
                        match felrax_core::group::mls::prepare_remove_member(
                            stored_identity,
                            group.id,
                            &device_id,
                        ) {
                            Ok(bundle) => {
                                match felrax_core::group::mls::apply_pending_commit(
                                    stored_identity,
                                    group.id,
                                ) {
                                    Ok(state) => {
                                        group.key_epoch = state.epoch;
                                        let _ = group.remove_member(&local_device_id, &device_id);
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
                                    Err(error) => log::warn!(
                                        "Unable to apply local MLS member removal: {error}"
                                    ),
                                }
                            }
                            Err(error) => log::warn!("Unable to remove MLS group member: {error}"),
                        }
                    }
                    MemberViewAction::RetryInvite(device_id) => {
                        let invite_id = group
                            .members
                            .get(&device_id)
                            .and_then(|member| member.invite_id.clone())
                            .unwrap_or_default();
                        if self.profile_store.is_hosted_view() {
                            self.profile_store.forward_hosted_command(
                                PluginCommand::InviteGroupMember {
                                    id: display_group_id(group.id),
                                    device_id,
                                },
                            );
                        } else {
                            match felrax_core::group::discovery::retry_outbound_invite(
                                &invite_id,
                                felrax_core::time::now_ts().seconds.max(0) as u64,
                            ) {
                                felrax_core::group::discovery::OutboundInviteRetry::Sent => {
                                    toasts.add(Toast::success("Invite resent"));
                                }
                                felrax_core::group::discovery::OutboundInviteRetry::Waiting {
                                    retry_at,
                                } => {
                                    toasts.add(Toast::info(format!(
                                        "Invite can be resent in {}s",
                                        retry_at.saturating_sub(
                                            felrax_core::time::now_ts().seconds.max(0) as u64,
                                        )
                                    )));
                                }
                                felrax_core::group::discovery::OutboundInviteRetry::Expired
                                | felrax_core::group::discovery::OutboundInviteRetry::Missing => {
                                    toasts.add(Toast::error(
                                        "Invite expired; remove the pending member before inviting again",
                                    ));
                                }
                            }
                        }
                    }
                    MemberViewAction::Invite(device) => {
                        if self.profile_store.is_hosted_view() {
                            self.profile_store.forward_hosted_command(
                                PluginCommand::InviteGroupMember {
                                    id: display_group_id(group.id),
                                    device_id: device.device_id.clone(),
                                },
                            );
                            toasts.add(Toast::success(format!(
                                "Secure invite requested from {}",
                                device.display_name
                            )));
                            drop(profile);
                            return;
                        }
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
                    finish_group_changes(&self.profile_store, hosted_groups_before);
                }
                return;
            }
            self.member_group_id = None;
        }

        let invites = discovery::pending_inbound_invites();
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
                        let request_id = invite.request_id.clone();
                        drop(profile);
                        if self.profile_store.is_hosted_view() {
                            self.profile_store.forward_hosted_command(
                                PluginCommand::DecideNearbyInvite {
                                    invite_request_id: request_id,
                                    accepted: true,
                                },
                            );
                            self.join_error = None;
                            self.tab = GroupTab::List;
                            return;
                        }
                        match discovery::accept_inbound_invite(&self.profile_store, &request_id) {
                            Ok(_) => {
                                self.join_error = None;
                                self.tab = GroupTab::List;
                            }
                            Err(error) => {
                                self.join_error =
                                    Some(format!("Unable to join MLS group: {error}"));
                            }
                        }
                        return;
                    }
                    Some(false) => {
                        if self.profile_store.is_hosted_view() {
                            self.profile_store.forward_hosted_command(
                                PluginCommand::DecideNearbyInvite {
                                    invite_request_id: invite.request_id.clone(),
                                    accepted: false,
                                },
                            );
                            continue;
                        }
                        discovery::publish_invite_decision(
                            &identity,
                            &invite.invite_id,
                            invite.group_id,
                            false,
                            felrax_core::time::now_ts().seconds.max(0) as u64,
                        );
                        discovery::take_inbound_invite(&invite.request_id);
                    }
                    None => {}
                }
            }
            ui.add_space(S8);
        }

        if changed {
            drop(profile);
            finish_group_changes(&self.profile_store, hosted_groups_before);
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

            let (default_protocol, protocol_config) = group_protocol_policy(&self.profile_store);
            if let Some(protocol) = default_protocol {
                self.new_group_protocol = protocol;
            } else if !protocol_config.allows(self.new_group_protocol) {
                if let Some(protocol) = protocol_config.first_enabled() {
                    self.new_group_protocol = protocol;
                }
            }

            if default_protocol.is_none() {
                ui.add_space(S16);
                ComponentLayout::section_title(ui, theme, "PROTOCOL");
                ui.add_space(S8);
                for protocol in [
                    GroupProtocol::Mls,
                    GroupProtocol::StaticGroupKey,
                    GroupProtocol::TransportOnly,
                ] {
                    if !protocol_config.allows(protocol) {
                        continue;
                    }
                    let selected = self.new_group_protocol == protocol;
                    if protocol_option_card(
                        ui,
                        theme,
                        protocol,
                        selected,
                        selected && self.new_group_protocol_expanded,
                    ) {
                        if selected {
                            self.new_group_protocol_expanded = !self.new_group_protocol_expanded;
                        } else {
                            self.new_group_protocol = protocol;
                            self.new_group_protocol_expanded = true;
                        }
                    }
                    ui.add_space(S8);
                }
            }

            ui.add_space(S10);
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

            let can_add = name_valid && protocol_config.allows(self.new_group_protocol);

            if create_group_button(ui, theme, can_add)
                || ui.input(|input| {
                    input.key_pressed(Key::Enter) && input.modifiers == Modifiers::NONE && can_add
                })
            {
                let selected_devices = available_devices
                    .into_iter()
                    .filter(|device| self.new_group_member_ids.contains(&device.device_id))
                    .collect::<Vec<_>>();
                if self.profile_store.is_hosted_view() {
                    self.profile_store.forward_hosted_command(
                        PluginCommand::CreateGroupWithMembers {
                            name: trimmed,
                            device_ids: selected_devices
                                .into_iter()
                                .map(|device| device.device_id)
                                .collect(),
                            protocol: Some(self.new_group_protocol),
                        },
                    );
                    self.new_group_member_ids.clear();
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(new_name_id, String::new());
                    });
                    self.tab = GroupTab::List;
                    drop(profile);
                    return;
                }
                let protocol = self.new_group_protocol;
                let group_id = match groups.add_with_protocol(&trimmed, stored_identity, protocol) {
                    Ok(group_id) => group_id,
                    Err(error) => {
                        self.join_error = Some(format!("Unable to create group: {error}"));
                        return;
                    }
                };

                if protocol == GroupProtocol::Mls {
                    for device in selected_devices {
                        felrax_core::group::discovery::begin_key_package_request(
                            stored_identity,
                            device,
                            group_id,
                            felrax_core::time::now_ts().seconds.max(0) as u64,
                        );
                    }
                } else {
                    drop(profile);
                    for device in selected_devices {
                        if let Err(error) = felrax_core::group::discovery::begin_static_invite(
                            &self.profile_store,
                            device,
                            group_id,
                            felrax_core::time::now_ts().seconds.max(0) as u64,
                        ) {
                            self.join_error = Some(format!("Unable to invite member: {error}"));
                        }
                    }
                    new_name.clear();
                    self.new_group_member_ids.clear();
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(new_name_id, new_name));
                    self.tab = GroupTab::List;
                    self.member_group_id = Some(group_id);
                    finish_group_changes(&self.profile_store, hosted_groups_before);
                    return;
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
                finish_group_changes(&self.profile_store, hosted_groups_before);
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
                    group.id,
                    &name,
                    group.protocol,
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
            finish_group_changes(&self.profile_store, hosted_groups_before);
        }
    }
}

fn group_protocol_policy(
    _profile_store: &ProfileStoreHandle,
) -> (Option<GroupProtocol>, GroupProtocolConfig) {
    if let Some(context) = felrax_core::platform::try_get_platform_context() {
        return (
            context.plugins.default_group_protocol(),
            context.plugins.group_protocol_config(),
        );
    }
    (None, GroupProtocolConfig::default())
}

fn protocol_option_card(
    ui: &mut Ui,
    theme: UiTheme,
    protocol: GroupProtocol,
    selected: bool,
    expanded: bool,
) -> bool {
    let height = if expanded { 96.0 } else { 64.0 };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let fill = if selected {
        theme.group_row_active
    } else if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };
    let border = if selected {
        theme.accent_green
    } else {
        theme.primary_soft
    };
    ui.painter().rect(
        rect,
        R8,
        fill,
        Stroke::new(if selected { 1.5 } else { SW }, border),
        StrokeKind::Inside,
    );

    let (title, subtitle, details, use_case, badge) = match protocol {
        GroupProtocol::Mls => (
            "MLS",
            "Ordered keys with rotation",
            "Ordered group encryption with key rotation.",
            "Best for reliable networks.",
            "MLS",
        ),
        GroupProtocol::StaticGroupKey => (
            "Static group key",
            "Static group key (AES-128-GCM)",
            "Each packet decrypts independently with the shared group key.",
            "Best for intermittent networks.",
            "AES-GCM",
        ),
        GroupProtocol::TransportOnly => (
            "Transport only",
            "Encryption handled by transport",
            "Felrax adds no group encryption or key state.",
            "Use when the transport supplies security.",
            "TRANSPORT",
        ),
    };
    let text_color = if selected {
        theme.accent_green
    } else {
        theme.text
    };
    ui.painter().text(
        rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(FM),
        text_color,
    );
    ui.painter().text(
        rect.left_top() + vec2(12.0, 34.0),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(F9),
        theme.text_muted,
    );

    let badge_rect = Rect::from_min_size(
        pos2(rect.right() - 64.0, rect.top() + 10.0),
        vec2(44.0, 18.0),
    );
    ui.painter().rect(
        badge_rect,
        8.0,
        if selected {
            theme.primary_soft
        } else {
            theme.secondary
        },
        Stroke::new(SW, theme.border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        badge,
        FontId::proportional(8.0),
        text_color,
    );
    ComponentIcons::paint(
        ui,
        pos2(rect.right() - 14.0, rect.top() + 19.0),
        if expanded {
            UiIcon::CaretDown
        } else {
            UiIcon::CaretRight
        },
        theme.text_muted,
        12.0,
    );

    if expanded {
        ui.painter().text(
            rect.left_top() + vec2(12.0, 55.0),
            Align2::LEFT_TOP,
            details,
            FontId::proportional(F9),
            theme.text,
        );
        ui.painter().text(
            rect.left_top() + vec2(12.0, 73.0),
            Align2::LEFT_TOP,
            use_case,
            FontId::proportional(F9),
            theme.text_muted,
        );
    }

    response.clicked()
}

fn finish_group_changes(profile_store: &ProfileStoreHandle, before: Option<Groups>) {
    let Some(before) = before else {
        profile_store.save();
        return;
    };
    let profile = profile_store.profile();
    let profile = profile.read();
    for old in before.entries.values() {
        if !profile.groups.is_in_group(old.id) {
            profile_store.forward_hosted_command(PluginCommand::RemoveGroup {
                id: display_group_id(old.id),
            });
        }
    }
    for group in profile.groups.entries.values() {
        let Some(old) = before.entries.values().find(|old| old.id == group.id) else {
            continue;
        };
        if old != group {
            profile_store.forward_hosted_command(PluginCommand::UpdateGroup {
                id: display_group_id(group.id),
                name: (old.name != group.name).then(|| group.name.clone()),
                enabled: (old.enabled != group.enabled).then_some(group.enabled),
                send: (old.send != group.send).then_some(group.send),
                receive: (old.receive != group.receive).then_some(group.receive),
                auto_send: (old.auto_send != group.auto_send).then_some(group.auto_send),
                location_send: (old.location_send != group.location_send)
                    .then_some(group.location_send),
            });
        }
    }
}
