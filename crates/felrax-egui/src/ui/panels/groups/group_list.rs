use super::{
    GroupRowAction, GroupsPanel,
    controls::{GroupRowState, group_row},
};
use crate::ui::{
    components::{
        BulkAction, ComponentButtons, UiTheme,
        tokens::{FS, S6, S8},
    },
    widgets::{Confirmation, ConfirmationResult},
};
use eframe::egui::{Id, RichText, Ui};
use felrax_core::{
    felrax_discovery::{GroupEvent, discovery_packet},
    group::{MemberStatus, discovery, display_group_id},
    profile::{Groups, Identity},
    time::now_ts,
};

impl GroupsPanel {
    pub(super) fn show_group_list(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        groups: &mut Groups,
        identity: &Identity,
        hosted: bool,
    ) -> (bool, Vec<anyhow::Result<discovery_packet::Body>>) {
        let mut names: Vec<String> = groups.entries.keys().cloned().collect();
        let mut group_events = Vec::new();
        let mut changed = false;

        names.sort_by_key(|name| name.to_lowercase());

        if !names.is_empty() {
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
                let Some(group) = groups.entries.get(&name) else {
                    continue;
                };

                if let Some(action) = group_row(
                    ui,
                    theme,
                    GroupRowState {
                        group_id: group.id,
                        name: &name,
                        online_members: {
                            let now = now_ts().seconds.max(0) as u64;
                            let online = discovery::visible(now)
                                .into_iter()
                                .map(|device| device.device_id)
                                .chain(std::iter::once(identity.device_id().to_owned()))
                                .collect::<std::collections::BTreeSet<_>>();
                            group
                                .members
                                .values()
                                .filter(|member| {
                                    member.status == MemberStatus::Active
                                        && online.contains(&member.device_id)
                                })
                                .count()
                        },
                        total_members: group
                            .members
                            .values()
                            .filter(|member| member.status == MemberStatus::Active)
                            .count(),
                        enabled: group.enabled,
                        auto_send: group.auto_send,
                        location_send: group.location_send,
                        has_unread_chat: {
                            let state = self.map_state.read();
                            let chat = state.chat.read();
                            chat.is_unread(&display_group_id(group.id))
                        },
                        is_only_group: group_count == 1,
                        delete_mode: self.delete_mode,
                        selected_for_delete: self.selected_for_delete.contains(&name),
                    },
                ) {
                    match action {
                        GroupRowAction::Delete => {
                            self.pending_delete = Some(name.clone());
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
                            if !hosted
                                && let Some(group) = groups.entries.get(&selected)
                            {
                                group_events.push(
                                    GroupEvent::for_departure(
                                        identity,
                                        group,
                                        now_ts().seconds.max(0) as u64,
                                    )
                                    .seal(group),
                                );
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
                if !hosted && let Some(group) = groups.entries.get(&name) {
                    group_events.push(
                        GroupEvent::for_departure(identity, group, now_ts().seconds.max(0) as u64)
                            .seal(group),
                    );
                }
                groups.remove(&name);
                changed = true;
            }
        }
        (changed, group_events)
    }
}
