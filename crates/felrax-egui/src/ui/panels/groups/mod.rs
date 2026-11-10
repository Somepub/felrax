use crate::ui::components::tokens::*;
use crate::ui_runtime::UiRuntime;

mod chat;
mod controls;
mod members;

use crate::ui::{
    components::{
        BulkAction, ButtonContent, ButtonSize, ButtonVariant, ComponentButtons, ComponentDisplay,
        ComponentIcons, ComponentInputs, ComponentLayout, ComponentPanelControls,
        EmptyStateContent, PanelControlItem, PanelShell, TextInputSpec, UiIcon, UiTheme,
    },
    state::UiStateHandle,
    toast::{Toast, Toasts},
    widgets::{Confirmation, ConfirmationResult},
};
use chat::*;
use controls::*;
use eframe::egui::{
    Align, Align2, Color32, FontId, Frame, Id, Key, Layout, Margin, Modifiers, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use felrax_core::felrax_discovery::{GroupEvent, GroupEventType};
use felrax_core::group::{
    GROUP_NAME_MAX_CHARS, GroupId, GroupProtocol, discovery, display_group_id,
};
use felrax_core::plugin::PluginCommand;
use felrax_core::profile::{Groups, LocalProfile, ProfileStoreHandle, TakServer};
use felrax_core::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    map::{ChatInput, MapStateHandle},
};
use members::*;
use std::{cell::Cell, collections::BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupRowAction {
    Delete,
    SelectForDelete(bool),
    SetEnabled(bool),
    SetAutoSend(bool),
    SetLocationSend(bool),
    ShowMembers,
    ShowChat,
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
    map_state: MapStateHandle,
    dispatcher: DispatcherHandle,
    member_group_id: Option<GroupId>,
    chat_group_id: Option<GroupId>,
    chat_input: String,
    join_error: Option<String>,
    pending_delete: Option<String>,
    delete_mode: bool,
    selected_for_delete: BTreeSet<String>,
    new_group_member_ids: BTreeSet<String>,
    tab: GroupTab,
}

impl GroupsPanel {
    pub fn is_chat_open(&self) -> bool {
        self.chat_group_id.is_some()
    }

    pub fn new(
        menu_state: UiStateHandle,
        profile_store: ProfileStoreHandle,
        map_state: MapStateHandle,
        dispatcher: DispatcherHandle,
    ) -> Self {
        Self {
            menu_state,
            profile_store,
            map_state,
            dispatcher,
            member_group_id: None,
            chat_group_id: None,
            chat_input: String::new(),
            join_error: None,
            pending_delete: None,
            delete_mode: false,
            selected_for_delete: BTreeSet::new(),
            new_group_member_ids: BTreeSet::new(),
            tab: GroupTab::List,
        }
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, toasts: &mut Toasts, runtime: &UiRuntime) {
        if !self.menu_state.read().show_groups {
            return;
        }

        if self
            .profile_store
            .profile()
            .read()
            .group_notifications
            .iter()
            .any(|event| !event.read)
        {
            self.profile_store.edit(|profile| {
                for event in &mut profile.group_notifications {
                    event.read = true;
                }
            });
        }
        self.menu_state.write().unread_group_notifications = 0;

        let (group_count, tak_servers) = {
            let profile = self.profile_store.profile();
            let profile = profile.read();
            (
                profile.groups.entries.len(),
                profile.settings.tak_servers.clone(),
            )
        };
        let mut tak_virtual_group_count = 0;
        let mut tak_group_lookups_pending = 0;
        for server in tak_servers.iter().filter(|server| server.enabled) {
            tak_virtual_group_count += 1;
            if let Some(status) = runtime.tak_server_group_status(&server.id) {
                if status.checked {
                    tak_virtual_group_count += status
                        .groups
                        .iter()
                        .filter(|group| !felrax_core::tak::is_tak_broadcast_chatroom(&group.name))
                        .count();
                } else {
                    tak_group_lookups_pending += 1;
                }
            } else {
                tak_group_lookups_pending += 1;
            }
        }
        let secure_groups = format!(
            "{group_count} secure {}",
            if group_count == 1 { "group" } else { "groups" }
        );
        let subtitle = if tak_servers.is_empty() {
            secure_groups
        } else if tak_group_lookups_pending > 0 {
            format!(
                "{secure_groups} · {tak_virtual_group_count} ATAK groups · checking {}",
                tak_group_lookups_pending
            )
        } else {
            format!("{secure_groups} · {tak_virtual_group_count} ATAK groups")
        };

        let tab = Cell::new(self.tab);
        let delete_mode = Cell::new(self.delete_mode);
        let delete_available = self.tab == GroupTab::List
            && self.member_group_id.is_none()
            && self.chat_group_id.is_none();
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
                        self.chat_group_id = None;
                        self.delete_mode = false;
                        self.selected_for_delete.clear();
                    }
                    self.show_body(
                        ui,
                        theme,
                        toasts,
                        runtime,
                        tak_virtual_group_count,
                        tak_group_lookups_pending,
                    );
                },
            );

        if response.close_clicked {
            self.menu_state.write().show_groups = false;
        }
    }

    fn show_body(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        toasts: &mut Toasts,
        runtime: &UiRuntime,
        tak_virtual_group_count: usize,
        tak_group_lookups_pending: usize,
    ) {
        let mut changed = false;

        let profile_handle = self.profile_store.profile();
        let mut profile = profile_handle.write();
        let LocalProfile {
            identity: stored_identity,
            groups,
            settings,
            ..
        } = &mut *profile;
        let tak_servers = &mut settings.tak_servers;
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
                let mut pending_invite = None;
                let mut removed_member = None;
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
                        let pending_invite = group
                            .members
                            .get(&device_id)
                            .filter(|member| {
                                member.status == felrax_core::group::MemberStatus::Pending
                            })
                            .and_then(|member| member.invite_id.clone());
                        if pending_invite.is_some() {
                            match group.remove_pending_member(&local_device_id, &device_id) {
                                Ok(_) => {
                                    if let Some(invite_id) = pending_invite {
                                        felrax_core::group::discovery::complete_outbound_invite(
                                            &invite_id,
                                        );
                                    }
                                    profile_changed = true;
                                }
                                Err(error) => self.join_error = Some(error.to_string()),
                            }
                        } else {
                            match group.remove_member(&local_device_id, &device_id) {
                                Ok(()) => {
                                    removed_member = Some(device_id);
                                    profile_changed = true;
                                }
                                Err(error) => self.join_error = Some(error.to_string()),
                            }
                        }
                    }
                    MemberViewAction::SetRole { device_id, role } => {
                        if self.profile_store.is_hosted_view() {
                            self.profile_store.forward_hosted_command(
                                PluginCommand::SetGroupMemberRole {
                                    id: display_group_id(group.id),
                                    device_id,
                                    role,
                                },
                            );
                            drop(profile);
                            return;
                        }
                        match group.set_member_role(&local_device_id, &device_id, role) {
                            Ok(()) => profile_changed = true,
                            Err(error) => self.join_error = Some(error.to_string()),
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
                                felrax_core::group::discovery::OutboundInviteRetry::Failed => {
                                    toasts.add(Toast::error("Invite could not be sent; try again"));
                                }
                            }
                        }
                    }
                    MemberViewAction::Invite(device) => {
                        if self.profile_store.is_hosted_view() {
                            let queued = self.profile_store.forward_hosted_command(
                                PluginCommand::InviteGroupMember {
                                    id: display_group_id(group.id),
                                    device_id: device.device_id.clone(),
                                },
                            );
                            if queued {
                                toasts.add(Toast::info(format!(
                                    "Invite request sent for {}",
                                    device.display_name
                                )));
                            } else {
                                toasts.add(Toast::error("Unable to send invite request"));
                            }
                            drop(profile);
                            return;
                        }
                        pending_invite = Some((device, group.id, group.protocol));
                    }
                    MemberViewAction::None => {}
                }
                let changed_group_id = group.id;
                drop(profile);
                if let Some((device, invite_group_id, _invite_protocol)) = pending_invite {
                    match felrax_core::group::discovery::begin_static_invite(
                        &self.profile_store,
                        device.clone(),
                        invite_group_id,
                        felrax_core::time::now_ts().seconds.max(0) as u64,
                    ) {
                        Ok(()) => {
                            toasts.add(Toast::success(format!(
                                "Secure invite requested from {}",
                                device.display_name
                            )));
                        }
                        Err(error) => {
                            self.join_error = Some(format!("Unable to invite member: {error}"));
                            toasts.add(Toast::error("Invite was not sent"));
                        }
                    }
                }
                if profile_changed {
                    let now = felrax_core::time::now_ts().seconds.max(0) as u64;
                    if let Err(error) = felrax_core::group::discovery::publish_group_roster(
                        &self.profile_store,
                        changed_group_id,
                        now,
                    ) {
                        log::warn!("Unable to publish group roster after member change: {error}");
                    }
                    if let Some(removed_device_id) = removed_member
                        && let Err(error) = GroupEvent::member_removed(
                            &self.profile_store,
                            changed_group_id,
                            &removed_device_id,
                        )
                    {
                        log::warn!(
                            "Unable to notify removed group member {removed_device_id}: {error}"
                        );
                    }
                    finish_group_changes(&self.profile_store, hosted_groups_before);
                    self.dispatcher.dispatch(DispatcherEvent::ProfileChanged);
                }
                return;
            }
            self.member_group_id = None;
        }

        if let Some(group_id) = self.chat_group_id {
            if let Some(group) = groups.entries.values().find(|group| group.id == group_id) {
                if show_group_chat(
                    ui,
                    theme,
                    group,
                    &self.map_state,
                    &self.dispatcher,
                    &mut self.chat_input,
                ) {
                    self.chat_group_id = None;
                    self.chat_input.clear();
                }
            } else {
                self.chat_group_id = None;
                self.chat_input.clear();
            }
            drop(profile);
            return;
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
                                self.join_error = Some(format!("Unable to join group: {error}"));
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
            let new_name_id = Id::unique("groups_panel_new_name");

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

            ui.add_space(S10);
            ComponentLayout::section_title(ui, theme, "INVITE MEMBERS");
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

            let protocol = felrax_core::platform::try_get_platform_context()
                .map(|context| context.plugins.default_group_protocol())
                .unwrap_or(GroupProtocol::StaticGroupKey);
            let can_add = name_valid && protocol.is_available();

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
                let group_id = match groups.add_with_protocol(&trimmed, stored_identity, protocol) {
                    Ok(group_id) => group_id,
                    Err(error) => {
                        self.join_error = Some(format!("Unable to create group: {error}"));
                        return;
                    }
                };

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
                self.dispatcher.dispatch(DispatcherEvent::ProfileChanged);
                return;
            }

            if changed {
                drop(profile);
                finish_group_changes(&self.profile_store, hosted_groups_before);
                self.dispatcher.dispatch(DispatcherEvent::ProfileChanged);
            }
            return;
        }

        let mut names: Vec<String> = groups.entries.keys().cloned().collect();
        let mut group_events = Vec::new();

        names.sort_by_key(|name| name.to_lowercase());

        if names.is_empty() && tak_virtual_group_count == 0 && tak_group_lookups_pending == 0 {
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
                        Id::unique("groups_select_all"),
                    ) {
                        if all_selected {
                            self.selected_for_delete.clear();
                        } else {
                            self.selected_for_delete = groups.entries.keys().cloned().collect();
                        }
                    }
                });
                ui.add_space(S8);
                match ComponentButtons::bulk_action_row(
                    ui,
                    theme,
                    self.selected_for_delete.len(),
                    Id::unique("groups_bulk"),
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
                    is_public,
                    {
                        let now = felrax_core::time::now_ts().seconds.max(0) as u64;
                        let online = discovery::visible(now)
                            .into_iter()
                            .map(|device| device.device_id)
                            .collect::<std::collections::BTreeSet<_>>();
                        let mut online = online;
                        online.insert(identity.device_id().to_owned());
                        group
                            .members
                            .values()
                            .filter(|member| {
                                member.status == felrax_core::group::MemberStatus::Active
                                    && online.contains(&member.device_id)
                            })
                            .count()
                    },
                    group
                        .members
                        .values()
                        .filter(|member| member.status == felrax_core::group::MemberStatus::Active)
                        .count(),
                    group.enabled,
                    group.auto_send,
                    group.location_send,
                    {
                        let state = self.map_state.read();
                        let chat = state.chat.read();
                        chat.is_unread(&display_group_id(group.id))
                    },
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
                        GroupRowAction::ShowChat => {
                            self.chat_group_id = groups.entries.get(&name).map(|group| group.id);
                            self.chat_input.clear();
                        }
                    }
                }

                ui.add_space(S8);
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
                                if hosted_groups_before.is_none()
                                    && let Some(group) = groups.entries.get(&selected)
                                {
                                    let event_type = if group.owner_device_id
                                        == identity.device_id()
                                    {
                                        GroupEventType::GroupDeleted
                                    } else {
                                        GroupEventType::GroupMemberLeft
                                    };
                                    group_events.push(GroupEvent::signed(
                                        &identity,
                                        group.id,
                                        event_type,
                                        None,
                                        felrax_core::time::now_ts().seconds.max(0) as u64,
                                        None,
                                    ));
                                }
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
                if hosted_groups_before.is_none()
                    && let Some(group) = groups.entries.get(&name)
                {
                    let event_type = if group.owner_device_id == identity.device_id() {
                        GroupEventType::GroupDeleted
                    } else {
                        GroupEventType::GroupMemberLeft
                    };
                    group_events.push(GroupEvent::signed(
                        &identity,
                        group.id,
                        event_type,
                        None,
                        felrax_core::time::now_ts().seconds.max(0) as u64,
                        None,
                    ));
                }
                groups.remove(&name);
                changed = true;
            }
        }

        let tak_servers_changed = show_tak_virtual_groups(ui, theme, runtime, tak_servers);

        if changed || tak_servers_changed {
            drop(profile);
            for event in group_events {
                if let Err(error) = event.publish() {
                    log::warn!("Unable to publish group deletion event: {error}");
                }
            }
            if changed {
                finish_group_changes(&self.profile_store, hosted_groups_before);
            } else {
                self.profile_store.save();
            }
        }
    }
}

fn show_tak_virtual_groups(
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
                if felrax_core::tak::is_tak_broadcast_chatroom(&group.name) {
                    continue;
                }
                let members = &group.members;
                let members_checked = group.members_checked;
                let members_error = group.members_error.as_deref();
                let outbound = group.outbound;
                if show_tak_group_card(
                    ui,
                    theme,
                    &server.id,
                    &server.name,
                    &group.name,
                    &mut group.active_outbound,
                    outbound,
                    "Members",
                    members,
                    members_checked,
                    members_error,
                    runtime,
                ) {
                    group.active = group.active_inbound || group.active_outbound;
                    groups_changed = true;
                }
                ui.add_space(S8);
            }
            if groups_changed {
                if runtime.set_tak_server_groups(&server.id, groups) {
                    log::info!(
                        "TAK channel subscription update queued server={}",
                        server.id
                    );
                }
            }
        } else {
            ui.label(
                RichText::new(format!("{} · Connecting…", server.name))
                    .size(F9)
                    .color(theme.text_muted),
            );
            ui.add_space(S6);
        }

        let broadcast_members = status.as_ref().map(|status| {
            status
                .groups
                .groups
                .iter()
                .find(|group| felrax_core::tak::is_tak_broadcast_chatroom(&group.name))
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
            &server.id,
            &server.name,
            felrax_core::tak::TAK_BROADCAST_CHATROOM,
            &mut server.tak_broadcast_chat_enabled,
            true,
            members_label,
            members,
            members_checked,
            members_error,
            runtime,
        ) {
            profile_changed = true;
        }
        ui.add_space(S8);
    }
    profile_changed
}

fn show_tak_group_card(
    ui: &mut Ui,
    theme: UiTheme,
    server_id: &str,
    server_name: &str,
    group_name: &str,
    enabled: &mut bool,
    toggle_available: bool,
    members_label: &str,
    members: &[felrax_core::profile::TakServerContact],
    members_checked: bool,
    members_error: Option<&str>,
    runtime: &UiRuntime,
) -> bool {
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
                        members_rect,
                        theme,
                        "",
                        expanded_id.with("toggle"),
                        if expanded {
                            ButtonVariant::Selected
                        } else {
                            ButtonVariant::Secondary
                        },
                        ButtonContent::IconOnly(UiIcon::Users),
                        true,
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
                        chat_rect,
                        theme,
                        "",
                        expanded_id.with("chat"),
                        ButtonVariant::Secondary,
                        ButtonContent::IconOnly(UiIcon::Chat),
                        true,
                    )
                    .on_hover_text("Group chat")
                    .clicked()
                    {
                        let _ = runtime.dispatcher().dispatch_chat(ChatInput::Open {
                            uid: felrax_core::tak::tak_server_group_chat_id(server_id, group_name),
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
                                theme,
                                "Chat",
                                Id::unique(("tak_contact_chat", server_id, &contact.uid)),
                                ButtonVariant::Secondary,
                                ButtonContent::IconLeading(UiIcon::Chat),
                                ButtonSize::Compact,
                                true,
                            ) {
                                let _ = runtime.dispatcher().dispatch_chat(ChatInput::Open {
                                    uid: felrax_core::tak::tak_server_contact_chat_id(
                                        server_id,
                                        &contact.uid,
                                    ),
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
