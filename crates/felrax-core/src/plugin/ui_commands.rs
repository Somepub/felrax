//! Ui commands handling for the plugin system.

use super::{
    PluginChatConversation, PluginError, PluginGroup, PluginGroupSnapshot, PluginHost,
    PluginManagedPlugin, PluginManagedState, PluginResult, PluginUiSnapshot, capability,
    plugin_error, require,
};
use crate::map;
use crate::{
    group::{MemberStatus, discovery, display_group_id},
    map::{ChatInput, MaintenanceInput},
    platform::{
        gps::{apply_profile_settings, searching_status_for},
        plugins::{PluginLifecycleState, PluginManager},
        try_get_platform_context,
    },
    profile::{MapCamera, Settings},
    time::now_ts,
};
use std::collections::BTreeSet;

impl PluginHost {
    pub(super) fn ui_snapshot(
        &self,
        capabilities: &BTreeSet<String>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        self.refresh_map_objects();
        let profile = self.profile_store.profile();
        let profile = profile.read();
        let mut groups = profile
            .groups
            .entries
            .values()
            .map(|group| {
                let can_view_audit =
                    group
                        .members
                        .get(profile.identity.device_id())
                        .is_some_and(|member| {
                            member.status == MemberStatus::Active
                                && member.role.can_manage_members()
                        });
                PluginGroupSnapshot {
                    group: PluginGroup::from(group),
                    members: group.members.values().cloned().collect(),
                    audit_log: if can_view_audit {
                        group.audit_log.clone()
                    } else {
                        Default::default()
                    },
                }
            })
            .collect::<Vec<_>>();
        groups.sort_by(|left, right| left.group.name.cmp(&right.group.name));
        let mut map_objects = self
            .state
            .lock()
            .objects
            .values()
            .cloned()
            .collect::<Vec<_>>();
        map_objects.sort_by(|left, right| left.id.cmp(&right.id));
        let (location_status, location_report, current_gps) = {
            let map_state = self.map_state.read();
            (
                map_state.location_status.read().clone(),
                map_state.location_report.read().clone(),
                map_state.current_gps.read().clone(),
            )
        };
        let mut settings = profile.settings.clone();
        settings.apply_platform_location_capabilities();
        Ok(PluginResult::UiSnapshot {
            snapshot: Box::new(PluginUiSnapshot {
                device_id: profile.identity.uid.clone(),
                callsign: profile.identity.callsign.clone(),
                settings,
                map_camera: profile.map_camera,
                location_status,
                location_report,
                current_gps,
                groups,
                map_objects,
                nearby_devices: discovery::visible(now_seconds()),
                pending_invites: discovery::pending_inbound_invites(),
                chats: self.chat_snapshot(),
                network_monitor: self.network.monitor().wire_snapshot(),
                plugins: self.managed_plugins(),
            }),
        })
    }

    pub(super) fn update_ui_profile(
        &self,
        capabilities: &BTreeSet<String>,
        callsign: String,
        settings: Settings,
        map_camera: Option<MapCamera>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        #[cfg(not(target_arch = "wasm32"))]
        let mut settings = settings;
        #[cfg(not(target_arch = "wasm32"))]
        {
            settings.apply_platform_location_capabilities();
        }
        log::info!(
            "Applying hosted location settings enabled={} mode={} interval={}s native_available={}",
            settings.location_enabled,
            settings.location_mode.label(),
            settings.location_interval_seconds(),
            settings.native_location_available,
        );
        let callsign = callsign.trim();
        if callsign.is_empty() || callsign.len() > 64 {
            return Err(plugin_error(
                "invalidCallsign",
                "callsign must contain 1 to 64 bytes",
            ));
        }
        let (location_source_changed, callsign_changed, pli_symbol_changed) =
            self.profile_store.edit(|profile| {
                let changed = profile.settings.location_mode != settings.location_mode;
                let callsign_changed = profile.identity.callsign != callsign;
                let pli_symbol_changed = profile.settings.pli_symbol != settings.pli_symbol;
                profile.identity.callsign = callsign.to_owned();
                profile.settings = settings.clone();
                profile.map_camera = map_camera;
                (changed, callsign_changed, pli_symbol_changed)
            });
        if location_source_changed {
            let map_state = self.map_state.read();
            *map_state.current_gps.write() = None;
            map_state.set_current_gps_cached(false);
            *map_state.location_status.write() =
                searching_status_for(settings.location_mode, settings.native_location_platform);
        }
        if pli_symbol_changed {
            self.dispatcher
                .dispatch_maintenance(map::MaintenanceInput::PublishPliAppearance);
        }
        if let Some(platform) = try_get_platform_context()
            && let Some(gps) = &platform.gps
            && let Err(error) = apply_profile_settings(gps, &settings)
        {
            log::warn!("Unable to apply hosted location settings: {error}");
        }
        self.refresh_ui_profile();
        if callsign_changed {
            self.refresh_groups();
            let group_ids = self
                .profile_store
                .profile()
                .read()
                .groups
                .entries
                .values()
                .map(|group| group.id)
                .collect::<Vec<_>>();
            let now = now_seconds();
            for group_id in group_ids {
                if let Err(error) =
                    discovery::publish_group_roster(&self.profile_store, group_id, now)
                {
                    log::warn!(
                        "Unable to publish group roster after callsign change group={group_id}: {error}"
                    );
                }
            }
        }
        self.dispatcher
            .dispatch(super::DispatcherEvent::ProfileChanged);
        if location_source_changed {
            self.refresh_location_status();
        }
        Ok(PluginResult::Accepted)
    }

    pub(super) fn create_group_with_members(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        name: String,
        device_ids: Vec<String>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        require(capabilities, capability::GROUPS_CREATE)?;
        let requested_device_ids = device_ids.into_iter().collect::<BTreeSet<_>>();
        let invite_devices = if requested_device_ids.is_empty() {
            Vec::new()
        } else {
            require(capabilities, capability::DISCOVERY)?;
            discovery::visible(now_seconds())
                .into_iter()
                .filter(|device| requested_device_ids.contains(&device.device_id))
                .collect::<Vec<_>>()
        };
        if invite_devices.len() != requested_device_ids.len() {
            return Err(plugin_error(
                "deviceUnavailable",
                "one or more selected devices are no longer discovered; refresh the device list and try again",
            ));
        }

        let result = self.create_group(plugin_id, request_id, capabilities, name)?;
        let PluginResult::Group { group } = &result else {
            return Ok(result);
        };
        let group_id = u128::from_str_radix(group.id.trim_start_matches("0x"), 16)
            .map_err(|_| plugin_error("invalidGroup", "created Group ID is invalid"))?;
        for device in invite_devices {
            discovery::begin_static_invite(
                &self.profile_store,
                device,
                group_id,
                now_seconds(),
            )
            .map_err(|error| plugin_error("inviteFailed", error.to_string()))?;
        }
        self.refresh_groups_with_context(super::PluginEventContext {
            cause: "group-create".to_owned(),
            plugin_id: Some(plugin_id.to_owned()),
            request_id: Some(request_id.to_owned()),
        });
        let group = self
            .state
            .lock()
            .groups
            .get(&display_group_id(group_id))
            .cloned()
            .ok_or_else(|| plugin_error("groupCreateFailed", "created group was not found"))?;
        Ok(PluginResult::Group { group })
    }

    pub(super) fn invite_group_member(
        &self,
        capabilities: &BTreeSet<String>,
        id: String,
        device_id: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        require(capabilities, capability::GROUPS_MEMBERS_MANAGE)?;
        let group_id = u128::from_str_radix(id.trim_start_matches("0x"), 16)
            .map_err(|_| plugin_error("invalidGroupId", "Group ID is invalid"))?;
        let device = discovery::visible(now_seconds())
            .into_iter()
            .find(|device| device.device_id == device_id)
            .ok_or_else(|| plugin_error("deviceUnavailable", "device is no longer discovered"))?;
        let profile = self.profile_store.profile();
        let profile = profile.read();
        let Some(group) = profile
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
        else {
            return Err(plugin_error(
                "groupNotFound",
                format!("Group {} does not exist", display_group_id(group_id)),
            ));
        };
        let authorized = group
            .members
            .get(profile.identity.device_id())
            .is_some_and(|member| {
                member.status == MemberStatus::Active && member.role.can_manage_members()
            });
        if !authorized {
            return Err(plugin_error(
                "groupInviteUnauthorized",
                "only active group administrators can invite members",
            ));
        }

        if let Some(invite_id) = profile
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
            .and_then(|group| group.members.get(&device_id))
            .filter(|member| member.status == MemberStatus::Pending)
            .and_then(|member| member.invite_id.as_deref())
        {
            match discovery::retry_outbound_invite(invite_id, now_seconds()) {
                discovery::OutboundInviteRetry::Sent => return Ok(PluginResult::Accepted),
                discovery::OutboundInviteRetry::Waiting { retry_at } => {
                    return Err(plugin_error(
                        "invitePending",
                        format!(
                            "invite is still awaiting a decision; retry in {}s",
                            retry_at.saturating_sub(now_seconds())
                        ),
                    ));
                }
                discovery::OutboundInviteRetry::Expired
                | discovery::OutboundInviteRetry::Missing => {
                    return Err(plugin_error(
                        "inviteExpired",
                        "the previous invite expired; remove the pending member before inviting again",
                    ));
                }
                discovery::OutboundInviteRetry::Failed => {
                    return Err(plugin_error(
                        "inviteSendFailed",
                        "the invite could not be sent; try again",
                    ));
                }
            }
        }
        drop(profile);
        discovery::begin_static_invite(&self.profile_store, device, group_id, now_seconds())
            .map_err(|error| plugin_error("inviteFailed", error.to_string()))?;
        self.refresh_groups();
        Ok(PluginResult::Accepted)
    }

    pub(super) fn decide_nearby_invite(
        &self,
        capabilities: &BTreeSet<String>,
        invite_request_id: String,
        accepted: bool,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        let request = discovery::pending_inbound_invites()
            .into_iter()
            .find(|request| request.request_id == invite_request_id)
            .ok_or_else(|| plugin_error("inviteNotFound", "invite is no longer pending"))?;
        if accepted {
            discovery::accept_inbound_invite(&self.profile_store, &invite_request_id)
                .map_err(|error| plugin_error("invalidInvite", error.to_string()))?;
        } else {
            let profile = self.profile_store.profile();
            discovery::publish_invite_decision(
                &profile.read().identity,
                &request.invite_id,
                request.group_id,
                false,
                &request.sender_signing_public_key,
                now_seconds(),
            );
            discovery::take_inbound_invite(&invite_request_id);
        }
        self.refresh_inbound_invites();
        Ok(PluginResult::Accepted)
    }

    pub(super) fn send_chat_message(
        &self,
        capabilities: &BTreeSet<String>,
        to_uid: String,
        text: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        let text = text.trim();
        if to_uid.trim().is_empty() || text.is_empty() || text.len() > 4_096 {
            return Err(plugin_error(
                "invalidChatMessage",
                "chat recipient and message are required; messages may contain at most 4096 bytes",
            ));
        }
        self.dispatcher.dispatch_chat(ChatInput::SendMessage {
            to_uid,
            text: text.to_owned(),
        });
        Ok(PluginResult::Accepted)
    }

    pub(super) fn send_group_chat_message(
        &self,
        capabilities: &BTreeSet<String>,
        group_id: String,
        text: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        let group_id = u128::from_str_radix(group_id.trim_start_matches("0x"), 16)
            .map_err(|_| plugin_error("invalidGroupId", "group ID must be hexadecimal"))?;
        let text = text.trim();
        if text.is_empty() || text.len() > 4_096 {
            return Err(plugin_error(
                "invalidChatMessage",
                "group chat message is required and may contain at most 4096 bytes",
            ));
        }
        self.dispatcher.dispatch_chat(ChatInput::SendGroupMessage {
            group_id,
            text: text.to_owned(),
        });
        Ok(PluginResult::Accepted)
    }

    pub(super) fn clear_local_map_objects(
        &self,
        capabilities: &BTreeSet<String>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        self.dispatcher
            .dispatch_maintenance(MaintenanceInput::ClearLocalMapObjects);
        Ok(PluginResult::Accepted)
    }

    pub(super) fn clear_network_monitor(
        &self,
        capabilities: &BTreeSet<String>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        self.network.monitor().clear();
        let snapshot = self.network.monitor().wire_snapshot();
        self.state.lock().network_monitor_sequence = None;
        self.publish(super::PluginEvent::NetworkMonitorReset { snapshot });
        Ok(PluginResult::Accepted)
    }

    pub(super) fn set_managed_plugin_enabled(
        &self,
        capabilities: &BTreeSet<String>,
        plugin_id: String,
        enabled: bool,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        let plugin = PluginManager::discover()
            .into_iter()
            .find(|plugin| plugin.id == plugin_id)
            .ok_or_else(|| plugin_error("pluginNotFound", "plugin is not installed"))?;
        let result = if enabled {
            self.set_plugin_enabled(&plugin.id, true);
            if plugin.development {
                PluginManager::activate_development(&plugin)
            } else {
                PluginManager::start(&plugin)
            }
        } else {
            let result = PluginManager::stop(&plugin);
            self.set_plugin_enabled(&plugin.id, false);
            result
        };
        result.map_err(|message| plugin_error("pluginLifecycleFailed", message))?;
        self.refresh_plugin_management_now();
        Ok(PluginResult::Accepted)
    }

    pub(super) fn uninstall_managed_plugin(
        &self,
        capabilities: &BTreeSet<String>,
        plugin_id: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::WEB_UI)?;
        let plugin = PluginManager::discover()
            .into_iter()
            .find(|plugin| plugin.id == plugin_id)
            .ok_or_else(|| plugin_error("pluginNotFound", "plugin is not installed"))?;
        PluginManager::uninstall(&plugin)
            .map_err(|message| plugin_error("pluginUninstallFailed", message))?;
        self.set_plugin_enabled(&plugin.id, false);
        self.refresh_plugin_management_now();
        Ok(PluginResult::Accepted)
    }

    pub(super) fn chat_snapshot(&self) -> Vec<PluginChatConversation> {
        let map_state = self.map_state.read();
        let chat = map_state.chat.read();
        let mut chats = chat
            .chats
            .iter()
            .map(|(device_id, messages)| PluginChatConversation {
                device_id: device_id.clone(),
                messages: messages.clone(),
                unread: chat.unread.get(device_id).copied().unwrap_or_default(),
            })
            .collect::<Vec<_>>();
        chats.sort_by(|left, right| left.device_id.cmp(&right.device_id));
        chats
    }

    pub fn managed_plugins(&self) -> Vec<PluginManagedPlugin> {
        if let Some(plugins) = self.state.lock().hosted_managed_plugins.clone() {
            return plugins;
        }
        let mut plugins = PluginManager::discover()
            .into_iter()
            .map(|plugin| {
                let status = PluginManager::status(&plugin);
                PluginManagedPlugin {
                    plugin_id: plugin.id.clone(),
                    name: plugin.name,
                    version: plugin.version,
                    capabilities: plugin.capabilities,
                    development: plugin.development,
                    enabled: self.is_plugin_enabled(&plugin.id)
                        && status.state != PluginLifecycleState::Stopped,
                    state: match status.state {
                        PluginLifecycleState::Stopped => PluginManagedState::Stopped,
                        PluginLifecycleState::Starting => PluginManagedState::Starting,
                        PluginLifecycleState::Running => PluginManagedState::Running,
                        PluginLifecycleState::Unresponsive => PluginManagedState::Unresponsive,
                        PluginLifecycleState::Crashed => PluginManagedState::Crashed,
                    },
                    detail: status.detail,
                    sessions: status.sessions,
                }
            })
            .collect::<Vec<_>>();
        let discovered = plugins
            .iter()
            .map(|plugin| plugin.plugin_id.clone())
            .collect::<std::collections::BTreeSet<_>>();
        plugins.extend(
            self.registered_plugins()
                .into_iter()
                .filter(|plugin| {
                    plugin.plugin_id != "felrax.internal.webview"
                        && !discovered.contains(&plugin.plugin_id)
                        && plugin
                            .capabilities
                            .iter()
                            .any(|value| value == capability::WEB_UI)
                })
                .map(|plugin| PluginManagedPlugin {
                    plugin_id: plugin.plugin_id.clone(),
                    name: plugin.plugin_id,
                    version: "JavaScript".to_owned(),
                    capabilities: plugin.capabilities,
                    development: true,
                    enabled: plugin.enabled,
                    state: if plugin.connected {
                        PluginManagedState::Running
                    } else {
                        PluginManagedState::Stopped
                    },
                    detail: Some("JavaScript WebView plugin".to_owned()),
                    sessions: usize::from(plugin.connected),
                }),
        );
        plugins.sort_by(|left, right| left.name.cmp(&right.name));
        plugins
    }
}

fn now_seconds() -> u64 {
    now_ts().seconds.max(0) as u64
}
