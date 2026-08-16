use super::{
    PluginError, PluginHost, PluginResult, capability, context, parse_group_id, plugin_error,
    require,
};
use crate::{
    envelope::forget_group_key,
    group::{Group, display_group_id},
};
use std::collections::BTreeSet;

pub(super) struct GroupUpdate {
    pub id: String,
    pub name: Option<String>,
    pub passphrase: Option<String>,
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
        passphrase: String,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::GROUPS_CREATE)?;
        if name.trim().is_empty() {
            return Err(plugin_error("invalidGroup", "group name is required"));
        }
        let passphrase = if passphrase.is_empty() {
            Group::generate_passphrase(32)
        } else {
            require(capabilities, capability::GROUPS_CREDENTIALS_WRITE)?;
            passphrase
        };
        let id = self
            .profile_store
            .edit(|profile| profile.groups.add(name, passphrase));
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
            passphrase,
            enabled,
            send,
            receive,
            auto_send,
            location_send,
        } = update;
        require(capabilities, capability::GROUPS_SETTINGS_WRITE)?;
        if passphrase.is_some() {
            require(capabilities, capability::GROUPS_CREDENTIALS_WRITE)?;
        }
        let group_id = parse_group_id(&id)?;
        if passphrase.as_ref().is_some_and(String::is_empty) {
            return Err(plugin_error(
                "invalidGroup",
                "group passphrase cannot be empty",
            ));
        }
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
            if let Some(passphrase) = passphrase {
                group.passphrase = passphrase;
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

    pub(super) fn rotate_group_traffic_key(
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
                .values_mut()
                .find(|group| group.id == group_id)?;
            group.traffic_key = Group::generate_passphrase(43);
            group.key_epoch = group.key_epoch.saturating_add(1).max(1);
            Some(group.clone())
        });
        let Some(updated) = updated else {
            return Err(plugin_error("groupNotFound", "group does not exist"));
        };
        forget_group_key(group_id);
        self.refresh_groups_with_context(context(plugin_id, request_id));
        Ok(PluginResult::Group {
            group: (&updated).into(),
        })
    }
}
