use super::{
    PluginError, PluginHost, PluginResult, capability, context, parse_group_id, plugin_error,
    require,
};
use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::MlsMessageKind,
    group::{discovery::NearbyDevice, display_group_id, presence::GroupPresence},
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
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_CREATE)?;
        if name.trim().is_empty() {
            return Err(plugin_error("invalidGroup", "group name is required"));
        }
        let id = self
            .profile_store
            .edit(|profile| {
                let profile = &mut *profile;
                profile.groups.add(name, &mut profile.identity)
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
            let group = profile
                .groups
                .entries
                .values()
                .find(|group| group.id == group_id)?;
            let group = group.clone();
            let bundle =
                crate::group::mls::prepare_epoch_update(&mut profile.identity, group_id).ok()?;
            Some((group, bundle))
        });
        let Some((updated, bundle)) = updated else {
            return Err(plugin_error("groupNotFound", "group does not exist"));
        };
        crate::network::publish(EnvelopeBuilder::mls(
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
                || actor_member.status != crate::group::MemberStatus::Active
                || device_id == group.owner_device_id
                || !group.members.contains_key(&device_id)
            {
                return None;
            }
            let bundle = crate::group::mls::prepare_remove_member(
                &mut profile.identity,
                group_id,
                &device_id,
            )
            .ok()?;
            let group = profile
                .groups
                .entries
                .values()
                .find(|group| group.id == group_id)?;
            Some((group.clone(), bundle))
        });
        let Some((group, bundle)) = updated else {
            return Err(plugin_error(
                "memberRemovalFailed",
                "member does not exist or the local device is not an administrator",
            ));
        };
        crate::network::publish(EnvelopeBuilder::mls(
            group_id,
            MlsMessageKind::MlsCommit,
            bundle.epoch,
            bundle.commit,
        ));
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
        role: crate::group::MemberRole,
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
                actor.status == crate::group::MemberStatus::Active
                    && actor.role == crate::group::MemberRole::Owner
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
            crate::group::MemberRole::Admin => crate::felrax_message::GroupMemberRole::GroupAdmin,
            crate::group::MemberRole::Observer => {
                crate::felrax_message::GroupMemberRole::GroupObserver
            }
            crate::group::MemberRole::Member => crate::felrax_message::GroupMemberRole::GroupMember,
            crate::group::MemberRole::Owner => {
                return Err(plugin_error(
                    "memberRoleUpdateFailed",
                    "ownership transfer is not supported",
                ));
            }
        };
        crate::network::publish_group_command(
            &self.profile_store,
            group_id,
            crate::felrax_message::Command {
                cmd: Some(crate::felrax_message::command::Cmd::SetGroupMemberRole(
                    crate::felrax_message::SetGroupMemberRole {
                        device_id,
                        role: role as i32,
                    },
                )),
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
        let now = crate::time::now_ts().seconds.max(0) as u64;
        Ok(PluginResult::NearbyDevices {
            devices: crate::group::discovery::visible(now),
        })
    }

    pub(super) fn create_discovery_announcement(
        &self,
        capabilities: &BTreeSet<String>,
        discovery_id: String,
        display_name: Option<String>,
        device_capabilities: Vec<String>,
        expires_at: u64,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::DISCOVERY)?;
        let now = crate::time::now_ts().seconds.max(0) as u64;
        if discovery_id.trim().is_empty() || expires_at <= now || expires_at > now + 300 {
            return Err(plugin_error(
                "invalidDiscoveryAnnouncement",
                "discovery ID and an expiry within five minutes are required",
            ));
        }
        let device = self
            .profile_store
            .edit(|profile| {
                let mls_key_package =
                    crate::group::mls::discovery_key_package(&mut profile.identity, now)?;
                let mut device = NearbyDevice {
                    discovery_id,
                    device_id: profile.identity.device_id().to_owned(),
                    display_name: display_name.unwrap_or_else(|| profile.identity.callsign.clone()),
                    signing_public_key: profile.identity.signing_public_key(),
                    encryption_public_key: profile.identity.encryption_public_key(),
                    capabilities: device_capabilities,
                    mls_key_package,
                    expires_at,
                    signature: Vec::new(),
                };
                device.sign(&profile.identity);
                anyhow::Ok(device)
            })
            .map_err(|error| plugin_error("discoveryKeyPackageFailed", error.to_string()))?;
        crate::group::discovery::register_local_discovery_id(device.discovery_id.clone());
        Ok(PluginResult::DiscoveryAnnouncement { device })
    }

    pub(super) fn announce_nearby_device(
        &self,
        capabilities: &BTreeSet<String>,
        device: NearbyDevice,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::DISCOVERY)?;
        let now = crate::time::now_ts().seconds.max(0) as u64;
        if !device.verify() || device.expires_at <= now || device.expires_at > now + 300 {
            return Err(plugin_error(
                "invalidDiscoveryAnnouncement",
                "nearby announcement signature or expiry is invalid",
            ));
        }
        crate::group::discovery::announce(device.clone());
        self.publish(super::PluginEvent::NearbyDeviceUpdated { device });
        Ok(PluginResult::Accepted)
    }

    pub(super) fn remove_nearby_device(
        &self,
        capabilities: &BTreeSet<String>,
        discovery_id: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::DISCOVERY)?;
        crate::group::discovery::remove(&discovery_id);
        self.publish(super::PluginEvent::NearbyDeviceRemoved { discovery_id });
        Ok(PluginResult::Accepted)
    }

    pub(super) fn accept_nearby_invite(
        &self,
        capabilities: &BTreeSet<String>,
        request: crate::group::discovery::NearbyInviteRequest,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::DISCOVERY)?;
        require(capabilities, capability::GROUPS_CREATE)?;
        if !request.verify() {
            return Err(plugin_error(
                "invalidInvite",
                "nearby invite owner signature is invalid",
            ));
        }
        let group = self.profile_store.edit(|profile| -> anyhow::Result<_> {
            let state = crate::group::mls::join_group(&mut profile.identity, &request.welcome)?;
            if state.group_id != request.group_id {
                anyhow::bail!("MLS Welcome Group ID does not match invite");
            }
            let id =
                profile
                    .groups
                    .add_with_id(request.group_id, request.group_name, &profile.identity);
            let group = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == id)
                .ok_or_else(|| anyhow::anyhow!("joined group was not created"))?;
            group.key_epoch = state.epoch;
            group.owner_device_id = request.owner_device_id;
            group.members = request.members;
            group.add_or_update_member(crate::group::GroupMember::from_identity(
                &profile.identity,
                crate::group::MemberRole::Member,
            ));
            Ok(group.clone())
        });
        let group = group.map_err(|error| plugin_error("invalidInvite", error.to_string()))?;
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
        let now = crate::time::now_ts().seconds.max(0) as u64;
        Ok(PluginResult::GroupPresence {
            presence: self.state.lock().presence.active(group_id, now),
        })
    }

    pub(super) fn create_group_presence(
        &self,
        capabilities: &BTreeSet<String>,
        id: String,
        presence_capabilities: Vec<String>,
        app_version: String,
        ttl_secs: u64,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_PRESENCE)?;
        let group_id = parse_group_id(&id)?;
        let now = crate::time::now_ts().seconds.max(0) as u64;
        let profile = self.profile_store.profile();
        let profile = profile.read();
        let active = profile
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
            .and_then(|group| group.members.get(profile.identity.device_id()))
            .is_some_and(|member| member.status == crate::group::MemberStatus::Active);
        if !active {
            return Err(plugin_error(
                "notGroupMember",
                "local device is not an active member",
            ));
        }
        let mut presence = GroupPresence {
            group_id,
            device_id: profile.identity.device_id().to_owned(),
            display_name: profile.identity.callsign.clone(),
            capabilities: presence_capabilities,
            app_version,
            observed_at: now,
            expires_at: now + ttl_secs.clamp(15, 300),
            invite_id: None,
            signing_public_key: [0; 32],
            encryption_public_key: [0; 32],
            signature: Vec::new(),
        };
        presence.sign(&profile.identity);
        Ok(PluginResult::GroupPresence {
            presence: vec![presence],
        })
    }

    pub(super) fn observe_group_presence(
        &self,
        capabilities: &BTreeSet<String>,
        presence: GroupPresence,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_PRESENCE)?;
        if !presence.verify()
            || crate::profile::uid_for_public_key(&presence.signing_public_key)
                != presence.device_id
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
            if member.status != crate::group::MemberStatus::Active
                || member.signing_public_key != presence.signing_public_key
            {
                return false;
            }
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
        Ok(PluginResult::Accepted)
    }
}
