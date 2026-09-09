use super::{
    PluginError, PluginHost, PluginResult, capability, context, parse_group_id, plugin_error,
    require,
};
use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::{Command, GroupMemberRole, MlsMessageKind, SetGroupMemberRole, command::Cmd},
    group::{
        GroupProtocol, MemberRole, MemberStatus,
        discovery::{self, NearbyDevice},
        display_group_id, mls,
        presence::GroupPresence,
    },
    network, profile, time,
};
use std::collections::BTreeSet;

pub(super) struct GroupUpdate {
    pub id: String,
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub send: Option<bool>,
    pub receive: Option<bool>,
    pub auto_send: Option<bool>,
    pub location_send: Option<bool>,
}

impl PluginHost {
    pub(super) fn list_groups(
        &self,
        capabilities: &BTreeSet<String>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_READ)?;
        Ok(PluginResult::Groups {
            groups: self.state.lock().groups.values().cloned().collect(),
        })
    }

    pub(super) fn create_group(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        name: String,
        protocol: Option<GroupProtocol>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_CREATE)?;
        if name.trim().is_empty() {
            return Err(plugin_error("invalidGroup", "group name is required"));
        }
        let id = self
            .profile_store
            .edit(|profile| {
                let profile = &mut *profile;
                let protocol_config = self.group_protocol_config();
                let protocol = protocol
                    .or_else(|| self.default_group_protocol())
                    .or_else(|| protocol_config.first_enabled())
                    .ok_or_else(|| anyhow::anyhow!("no group protocol is enabled"))?;
                if !protocol_config.allows(protocol) {
                    return Err(anyhow::anyhow!("requested group protocol is disabled"));
                }
                profile
                    .groups
                    .add_with_protocol(name, &mut profile.identity, protocol)
            })
            .map_err(|error| plugin_error("groupCreateFailed", error.to_string()))?;
        self.refresh_groups_with_context(context(plugin_id, request_id));
        let group = self
            .state
            .lock()
            .groups
            .get(&display_group_id(id))
            .cloned()
            .ok_or_else(|| plugin_error("groupCreateFailed", "created group was not found"))?;
        Ok(PluginResult::Group { group })
    }

    pub(super) fn update_group(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        update: GroupUpdate,
    ) -> Result<PluginResult, PluginError> {
        let GroupUpdate {
            id,
            name,
            enabled,
            send,
            receive,
            auto_send,
            location_send,
        } = update;
        require(capabilities, capability::GROUPS_SETTINGS_WRITE)?;
        let group_id = parse_group_id(&id)?;
        if let Some(new_name) = name.as_ref()
            && self
                .profile_store
                .profile()
                .read()
                .groups
                .entries
                .get(new_name)
                .is_some_and(|group| group.id != group_id)
        {
            return Err(plugin_error(
                "groupNameConflict",
                "another group already uses that name",
            ));
        }
        let updated = self.profile_store.edit(|profile| {
            let old_name = profile
                .groups
                .entries
                .iter()
                .find(|(_, group)| group.id == group_id)
                .map(|(name, _)| name.clone())?;
            let mut group = profile.groups.entries.remove(&old_name)?;
            if let Some(name) = name
                && !name.trim().is_empty()
            {
                group.name = name;
            }
            if let Some(value) = enabled {
                group.enabled = value;
            }
            if let Some(value) = send {
                group.send = value;
            }
            if let Some(value) = receive {
                group.receive = value;
            }
            if let Some(value) = location_send {
                group.location_send = value;
            }
            let new_name = group.name.clone();
            profile.groups.entries.insert(new_name, group);
            if let Some(value) = auto_send {
                profile.groups.set_auto_send(group_id, value);
            }
            profile
                .groups
                .entries
                .values()
                .find(|group| group.id == group_id)
                .cloned()
        });
        let Some(updated) = updated else {
            return Err(plugin_error("groupNotFound", "group does not exist"));
        };
        self.refresh_groups_with_context(context(plugin_id, request_id));
        Ok(PluginResult::Group {
            group: (&updated).into(),
        })
    }

    pub(super) fn remove_group(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        id: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_DELETE)?;
        let group_id = parse_group_id(&id)?;
        let removed = self.profile_store.edit(|profile| {
            let name = profile
                .groups
                .entries
                .iter()
                .find(|(_, group)| group.id == group_id)
                .map(|(name, _)| name.clone());
            if let Some(name) = name.as_deref() {
                profile.groups.remove(name);
            }
            name.is_some()
        });
        if !removed {
            return Err(plugin_error("groupNotFound", "group does not exist"));
        }
        self.refresh_groups_with_context(context(plugin_id, request_id));
        Ok(PluginResult::Accepted)
    }

    pub(super) fn update_group_epoch(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        id: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_CREDENTIALS_WRITE)?;
        let group_id = parse_group_id(&id)?;
        let updated = self.profile_store.edit(|profile| {
            if !profile
                .groups
                .entries
                .values()
                .any(|group| group.id == group_id)
            {
                return None;
            }
            let bundle = mls::prepare_epoch_update(&mut profile.identity, group_id).ok()?;
            let state = mls::apply_pending_commit(&mut profile.identity, group_id).ok()?;
            let group = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)?;
            group.key_epoch = state.epoch;
            Some((group.clone(), bundle))
        });
        let Some((updated, bundle)) = updated else {
            return Err(plugin_error("groupNotFound", "group does not exist"));
        };
        network::publish(EnvelopeBuilder::mls(
            group_id,
            MlsMessageKind::MlsCommit,
            bundle.epoch,
            bundle.commit,
        ));
        self.refresh_groups_with_context(context(plugin_id, request_id));
        Ok(PluginResult::Group {
            group: (&updated).into(),
        })
    }

    pub(super) fn list_group_members(
        &self,
        capabilities: &BTreeSet<String>,
        id: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_MEMBERS_READ)?;
        let group_id = parse_group_id(&id)?;
        let profile = self.profile_store.profile();
        let profile = profile.read();
        let group = profile
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
            .ok_or_else(|| plugin_error("groupNotFound", "group does not exist"))?;
        Ok(PluginResult::GroupMembers {
            members: group.members.values().cloned().collect(),
        })
    }

    pub(super) fn remove_group_member(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        id: String,
        device_id: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_MEMBERS_MANAGE)?;
        let group_id = parse_group_id(&id)?;
        let updated = self.profile_store.edit(|profile| {
            let actor = profile.identity.device_id().to_owned();
            let group = profile
                .groups
                .entries
                .values()
                .find(|group| group.id == group_id)?;
            let actor_member = group.members.get(&actor)?;
            if !actor_member.role.can_manage_members()
                || actor_member.status != MemberStatus::Active
                || device_id == group.owner_device_id
                || !group.members.contains_key(&device_id)
            {
                return None;
            }
            if group.protocol != GroupProtocol::Mls {
                let group = profile
                    .groups
                    .entries
                    .values_mut()
                    .find(|group| group.id == group_id)?;
                if let Some(member) = group.members.get_mut(&device_id) {
                    member.status = MemberStatus::Revoked;
                    member.revoked_at = Some(time::now_ts().seconds.max(0) as u64);
                }
                return Some((group.clone(), None));
            }
            let bundle =
                mls::prepare_remove_member(&mut profile.identity, group_id, &device_id).ok()?;
            let state = mls::apply_pending_commit(&mut profile.identity, group_id).ok()?;
            let group = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)?;
            group.key_epoch = state.epoch;
            if let Some(member) = group.members.get_mut(&device_id) {
                member.status = MemberStatus::Revoked;
                member.revoked_at = Some(time::now_ts().seconds.max(0) as u64);
            }
            Some((group.clone(), Some(bundle)))
        });
        let Some((group, bundle)) = updated else {
            return Err(plugin_error(
                "memberRemovalFailed",
                "member does not exist or the local device is not an administrator",
            ));
        };
        if let Some(bundle) = bundle {
            network::publish(EnvelopeBuilder::mls(
                group_id,
                MlsMessageKind::MlsCommit,
                bundle.epoch,
                bundle.commit,
            ));
        }
        self.refresh_groups_with_context(context(plugin_id, request_id));
        Ok(PluginResult::Group {
            group: (&group).into(),
        })
    }

    pub(super) fn set_group_member_role(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        id: String,
        device_id: String,
        role: MemberRole,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_MEMBERS_MANAGE)?;
        let group_id = parse_group_id(&id)?;
        let authorized = self.profile_store.edit(|profile| {
            let actor = profile.identity.device_id().to_owned();
            let group = profile
                .groups
                .entries
                .values()
                .find(|group| group.id == group_id)?;
            let actor = group.members.get(&actor)?;
            Some(
                actor.status == MemberStatus::Active
                    && actor.role == MemberRole::Owner
                    && group.members.contains_key(&device_id)
                    && device_id != group.owner_device_id,
            )
        });
        if authorized != Some(true) {
            return Err(plugin_error(
                "memberRoleUpdateFailed",
                "only the owner can change this member role",
            ));
        }
        let role = match role {
            MemberRole::Admin => GroupMemberRole::GroupAdmin,
            MemberRole::Observer => GroupMemberRole::GroupObserver,
            MemberRole::Member => GroupMemberRole::GroupMember,
            MemberRole::Owner => {
                return Err(plugin_error(
                    "memberRoleUpdateFailed",
                    "ownership transfer is not supported",
                ));
            }
        };
        network::publish_group_command(
            &self.profile_store,
            group_id,
            Command {
                cmd: Some(Cmd::SetGroupMemberRole(SetGroupMemberRole {
                    device_id,
                    role: role as i32,
                })),
            },
        )
        .map_err(|error| {
            plugin_error(
                "memberRoleUpdateFailed",
                format!("unable to publish member role update: {error}"),
            )
        })?;
        self.refresh_groups_with_context(context(plugin_id, request_id));
        Ok(PluginResult::Accepted)
    }

    pub(super) fn list_nearby_devices(
        &self,
        capabilities: &BTreeSet<String>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::DISCOVERY)?;
        let now = time::now_ts().seconds.max(0) as u64;
        Ok(PluginResult::NearbyDevices {
            devices: discovery::visible(now),
        })
    }

    pub(super) fn announce_nearby_device(
        &self,
        capabilities: &BTreeSet<String>,
        device: NearbyDevice,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::DISCOVERY)?;
        let now = time::now_ts().seconds.max(0) as u64;
        if !device.verify() || device.expires_at <= now || device.expires_at > now + 900 {
            return Err(plugin_error(
                "invalidDiscoveryAnnouncement",
                "nearby announcement signature or expiry is invalid",
            ));
        }
        discovery::announce(device.clone());
        self.publish(super::PluginEvent::NearbyDeviceUpdated { device });
        Ok(PluginResult::Accepted)
    }

    pub(super) fn remove_nearby_device(
        &self,
        capabilities: &BTreeSet<String>,
        discovery_id: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::DISCOVERY)?;
        discovery::remove(&discovery_id);
        self.publish(super::PluginEvent::NearbyDeviceRemoved { discovery_id });
        Ok(PluginResult::Accepted)
    }

    pub(super) fn accept_nearby_invite(
        &self,
        capabilities: &BTreeSet<String>,
        request: discovery::NearbyInviteRequest,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::DISCOVERY)?;
        require(capabilities, capability::GROUPS_CREATE)?;
        if !request.verify() {
            return Err(plugin_error(
                "invalidInvite",
                "nearby invite owner signature is invalid",
            ));
        }
        let group_id = discovery::accept_invite(&self.profile_store, &request)
            .map_err(|error| plugin_error("invalidInvite", error.to_string()))?;
        let profile = self.profile_store.profile();
        let group = profile
            .read()
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
            .cloned()
            .ok_or_else(|| plugin_error("invalidInvite", "joined group was not created"))?;
        self.refresh_groups();
        Ok(PluginResult::Group {
            group: (&group).into(),
        })
    }

    pub(super) fn list_group_presence(
        &self,
        capabilities: &BTreeSet<String>,
        id: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_PRESENCE)?;
        let group_id = parse_group_id(&id)?;
        let now = time::now_ts().seconds.max(0) as u64;
        Ok(PluginResult::GroupPresence {
            presence: self.state.lock().presence.active(group_id, now),
        })
    }

    pub(super) fn observe_group_presence(
        &self,
        capabilities: &BTreeSet<String>,
        presence: GroupPresence,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_PRESENCE)?;
        if !presence.verify()
            || profile::uid_for_public_key(&presence.signing_public_key) != presence.device_id
        {
            return Err(plugin_error(
                "invalidPresence",
                "presence signature or device identity is invalid",
            ));
        }
        let accepted = self.profile_store.edit(|profile| {
            let Some(group) = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == presence.group_id)
            else {
                return false;
            };
            let Some(member) = group.members.get_mut(&presence.device_id) else {
                return false;
            };
            if member.signing_public_key == [0; 32] {
                member.display_name.clone_from(&presence.display_name);
                member.signing_public_key = presence.signing_public_key;
                member.encryption_public_key = presence.encryption_public_key;
            }
            if member.status != MemberStatus::Active
                || member.signing_public_key != presence.signing_public_key
            {
                return false;
            }
            member.display_name.clone_from(&presence.display_name);
            member.last_seen = Some(presence.observed_at);
            true
        });
        if !accepted {
            return Err(plugin_error(
                "unknownGroupMember",
                "presence is not from an active member",
            ));
        }
        let profile = self.profile_store.profile();
        let profile = profile.read();
        let member = profile
            .groups
            .entries
            .values()
            .find(|group| group.id == presence.group_id)
            .and_then(|group| group.members.get(&presence.device_id));
        self.state.lock().presence.observe(presence.clone(), member);
        self.publish(super::PluginEvent::GroupPresenceUpdated { presence });
        self.dispatcher
            .dispatch(super::DispatcherEvent::ProfileChanged);
        Ok(PluginResult::Accepted)
    }
}
