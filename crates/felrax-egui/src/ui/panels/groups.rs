//! Group chat, controls, and member management.

mod chat;
mod controls;
mod group_list;
mod management;
mod members;
mod tak_groups;

use crate::{
    ui::{
        components::{
            ButtonContent, ButtonVariant, ComponentButtons, ComponentDisplay, ComponentIcons,
            ComponentLayout, ComponentPanelControls, PanelControlItem, PanelShell, UiIcon, UiTheme,
            tokens::{
                AVATAR_PALETTES, FL, FM, FMONO, FS, R6, R10, R14, S4, S6, S8, S10, S12, S16, SW,
            },
        },
        state::UiStateHandle,
        toast::Toasts,
    },
    ui_runtime::UiRuntime,
};
use controls::{back_to_groups_link, draw_avatar_circle};
use eframe::egui::{
    Align2, Color32, FontId, Id, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    group::{GroupId, display_group_id},
    map::MapStateHandle,
    plugin::PluginCommand,
    profile::{Groups, ProfileStoreHandle},
    tak::is_tak_broadcast_chatroom,
};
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
    tak_view: tak_groups::TakGroupView,
    member_group_id: Option<GroupId>,
    chat_group_id: Option<GroupId>,
    pending_group_read: Option<String>,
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
        self.chat_group_id.is_some() || self.tak_view.chat.is_some()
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
            tak_view: Default::default(),
            member_group_id: None,
            chat_group_id: None,
            pending_group_read: None,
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
                        .filter(|group| !is_tak_broadcast_chatroom(&group.name))
                        .count();
                } else {
                    tak_group_lookups_pending += 1;
                }
            } else {
                tak_group_lookups_pending += 1;
            }
        }
        let secure_groups = format!(
            "{group_count} {}",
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
            && self.tak_view.members.is_none()
            && self.member_group_id.is_none()
            && !self.is_chat_open();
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
                        self.pending_group_read = None;
                        self.tak_view = Default::default();
                        self.member_group_id = None;
                        self.chat_group_id = None;
                        self.delete_mode = false;
                        self.selected_for_delete.clear();
                    }
                    self.show_body(ui, theme, toasts, runtime);
                },
            );

        if response.close_clicked {
            self.tak_view = Default::default();
            self.menu_state.write().show_groups = false;
        }
    }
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
