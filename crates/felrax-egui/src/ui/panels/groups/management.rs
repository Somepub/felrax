use super::{
    GroupTab, GroupsPanel,
    chat::{GroupChat, show_group_chat},
    controls::{create_group_button, invitation_card},
    finish_group_changes,
    members::{
        MemberViewAction, selectable_discovered_device_row, short_device_id, show_members_view,
    },
    tak_groups::show_tak_virtual_groups,
};
use crate::{
    ui::{
        components::{
            ComponentInputs, ComponentLayout, TextInputSpec, UiTheme,
            tokens::{F10, F11, FS, S4, S6, S8, S10},
        },
        toast::{Toast, Toasts},
    },
    ui_runtime::UiRuntime,
};
use eframe::egui::{Id, Key, Modifiers, RichText, Ui};
use felrax_core::{
    dispatcher::DispatcherEvent,
    felrax_discovery::GroupEvent,
    group::{
        GROUP_NAME_MAX_CHARS, GroupProtocol, MemberStatus,
        discovery::{
            self, OutboundInviteRetry, begin_static_invite, complete_outbound_invite,
            publish_group_roster, retry_outbound_invite, visible,
        },
        display_group_id,
    },
    platform::try_get_platform_context,
    plugin::PluginCommand,
    profile::LocalProfile,
    time::now_ts,
};
use std::collections::BTreeSet;

impl GroupsPanel {
    pub(super) fn show_body(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        toasts: &mut Toasts,
        runtime: &UiRuntime,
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
        let tak_servers = &settings.tak_servers;
        let identity = stored_identity.clone();
        let hosted_groups_before = self.profile_store.is_hosted_view().then(|| groups.clone());

        if let Some(uid) = self.tak_view.members.as_deref() {
            if !super::tak_groups::show_members(
                ui,
                theme,
                runtime,
                tak_servers,
                uid,
                (&identity.uid, &identity.callsign),
            ) {
                self.tak_view.members = None;
            }
            return;
        }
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
                            .filter(|member| member.status == MemberStatus::Pending)
                            .and_then(|member| member.invite_id.clone());
                        if pending_invite.is_some() {
                            match group.remove_pending_member(&local_device_id, &device_id) {
                                Ok(_) => {
                                    if let Some(invite_id) = pending_invite {
                                        complete_outbound_invite(&invite_id);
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
                            match retry_outbound_invite(&invite_id, now_ts().seconds.max(0) as u64)
                            {
                                OutboundInviteRetry::Sent => {
                                    toasts.add(Toast::success("Invite resent"));
                                }
                                OutboundInviteRetry::Waiting { retry_at } => {
                                    toasts.add(Toast::info(format!(
                                        "Invite can be resent in {}s",
                                        retry_at.saturating_sub(now_ts().seconds.max(0) as u64,)
                                    )));
                                }
                                OutboundInviteRetry::Expired | OutboundInviteRetry::Missing => {
                                    toasts.add(Toast::error(
                                        "Invite expired; remove the pending member before inviting again",
                                    ));
                                }
                                OutboundInviteRetry::Failed => {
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
                    match begin_static_invite(
                        &self.profile_store,
                        device.clone(),
                        invite_group_id,
                        now_ts().seconds.max(0) as u64,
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
                    let now = now_ts().seconds.max(0) as u64;
                    if let Err(error) =
                        publish_group_roster(&self.profile_store, changed_group_id, now)
                    {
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

        if self.is_chat_open() {
            let target = if let Some(uid) = self.tak_view.chat.as_deref() {
                felrax_core::tak::parse_tak_server_group_chat_id(uid).and_then(|(id, name)| {
                    let server = tak_servers.iter().find(|s| s.enabled && s.id == id)?;
                    let state = self.map_state.read();
                    let chat = state.chat.read();
                    if chat.tak_room_removed(uid) || chat.tak_room_hidden(uid) {
                        return None;
                    }
                    let roster = chat.tak_room_roster(uid);
                    drop(chat);
                    drop(state);
                    let status = runtime.tak_server_status(id).unwrap_or_default();
                    let mut subtitle = server.name.clone();
                    let mut directed = None;
                    let allowed = if felrax_core::tak::is_tak_broadcast_chatroom(name) {
                        true
                    } else if let Some(channel) =
                        status.groups.groups.iter().find(|g| g.name == name)
                    {
                        channel.outbound && channel.active_outbound
                    } else {
                        let own = server
                            .tak_callsign
                            .as_deref()
                            .filter(|v| !v.trim().is_empty())
                            .unwrap_or(&identity.callsign);
                        let (recipients, missing) = crate::ui::widgets::resolve_room(
                            &roster,
                            &status.contacts,
                            &identity.uid,
                            own,
                        );
                        let available = !recipients.is_empty();
                        subtitle.push_str(&format!(" · {} recipients", recipients.len()));
                        if missing > 0 {
                            subtitle.push_str(&format!(" · {missing} unresolved"));
                        }
                        directed = Some((roster, recipients));
                        available
                    };
                    Some(GroupChat::Tak {
                        uid,
                        name,
                        subtitle,
                        directed,
                        can_send: server.send_to_tak && allowed,
                    })
                })
            } else {
                groups
                    .entries
                    .values()
                    .find(|g| Some(g.id) == self.chat_group_id)
                    .map(GroupChat::Felrax)
            };
            if target.is_none_or(|target| {
                show_group_chat(
                    ui,
                    theme,
                    target,
                    &self.map_state,
                    &self.dispatcher,
                    &mut self.pending_group_read,
                    &mut self.chat_input,
                )
            }) {
                self.chat_group_id = None;
                self.tak_view.chat = None;
                self.pending_group_read = None;
                ComponentInputs::clear_text_input("groups_chat_input", &mut self.chat_input);
            }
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
                            &invite.sender_signing_public_key,
                            now_ts().seconds.max(0) as u64,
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

            let now = now_ts().seconds.max(0) as u64;
            let available_devices = visible(now)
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

            let protocol = try_get_platform_context()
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
                    if let Err(error) = begin_static_invite(
                        &self.profile_store,
                        device,
                        group_id,
                        now_ts().seconds.max(0) as u64,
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

        let (list_changed, group_events) =
            self.show_group_list(ui, theme, groups, &identity, hosted_groups_before.is_some());
        changed |= list_changed;

        show_tak_virtual_groups(
            ui,
            theme,
            runtime,
            tak_servers,
            (&identity.uid, &identity.callsign),
            &mut self.tak_view,
        );
        if self.tak_view.chat.is_some() {
            self.pending_group_read = None;
            ComponentInputs::clear_text_input("groups_chat_input", &mut self.chat_input);
        }

        if changed {
            drop(profile);
            for event in group_events {
                if let Err(error) = event.and_then(GroupEvent::publish_sealed) {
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
