//! Persisted group collection and selection of send, receive, and location destinations.
//! Entries are stored under display names but matched on the wire by group ID.
//! Auto-send selection changes as groups are added or removed; membership mutation
//! and remote lifecycle publication are handled by the group/controller layers.

use crate::{
    group::{
        GROUP_NAME_MAX_CHARS, Group, GroupId, GroupProtocol, MemberRole, MemberStatus,
        random_group_id, validate_group_name,
    },
    profile::Identity,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Groups {
    #[serde(default)]
    pub entries: HashMap<String, Group>,
}

impl Groups {
    pub fn add(
        &mut self,
        name: impl Into<String>,
        identity: &mut Identity,
    ) -> anyhow::Result<GroupId> {
        self.add_with_protocol(name, identity, GroupProtocol::StaticGroupKey)
    }

    pub fn add_with_protocol(
        &mut self,
        name: impl Into<String>,
        identity: &mut Identity,
        protocol: GroupProtocol,
    ) -> anyhow::Result<GroupId> {
        anyhow::ensure!(protocol.is_available(), "group protocol is not compiled in");
        let mut id = random_group_id();
        while self.is_in_group(id) {
            id = random_group_id();
        }
        let name = name.into();
        let name = validate_group_name(&name)?.to_owned();
        let id = self.add_with_id_and_protocol(id, name.clone(), identity, protocol);
        Ok(id)
    }

    pub fn is_in_group(&self, group_id: GroupId) -> bool {
        self.entries.values().any(|g| g.id == group_id)
    }

    pub fn name_for_id(&self, group_id: GroupId) -> Option<&str> {
        self.entries
            .values()
            .find(|group| group.id == group_id)
            .map(|group| group.name.as_str())
    }

    pub fn add_with_id(
        &mut self,
        id: GroupId,
        name: impl Into<String>,
        identity: &Identity,
    ) -> GroupId {
        self.add_with_id_and_protocol(id, name, identity, GroupProtocol::StaticGroupKey)
    }

    pub fn add_with_id_and_protocol(
        &mut self,
        id: GroupId,
        name: impl Into<String>,
        identity: &Identity,
        protocol: GroupProtocol,
    ) -> GroupId {
        let name = name.into();
        let name = name.trim();
        let name = if name.is_empty() {
            "Unnamed group"
        } else {
            name
        };
        let name: String = name.chars().take(GROUP_NAME_MAX_CHARS).collect();
        self.entries
            .retain(|_, group| !group.name.eq_ignore_ascii_case(&name));
        let had_one_group = self.entries.len() == 1;
        let mut group = Group::new_with_protocol(id, &name, identity, protocol);
        group.auto_send = self.entries.is_empty();
        let id = group.id;

        self.entries.insert(name, group);
        if had_one_group {
            for group in self.entries.values_mut() {
                group.auto_send = false;
            }
        }
        id
    }

    pub fn remove(&mut self, name: &str) {
        self.entries.remove(name);
        if self.entries.len() == 1
            && let Some(group) = self.entries.values_mut().next()
        {
            group.auto_send = true;
        }
    }

    pub fn active_send_groups(&self) -> Vec<GroupId> {
        self.entries
            .values()
            .filter(|g| g.enabled)
            .map(|g| g.id)
            .collect()
    }

    /// Fingerprint the group keys and rosters that are needed to apply server history.
    pub fn server_replay_fingerprint(&self) -> Vec<u8> {
        let mut groups = self
            .entries
            .values()
            .filter(|group| group.enabled)
            .collect::<Vec<_>>();
        groups.sort_unstable_by_key(|group| group.id);
        let mut hasher = Sha256::new();
        for group in groups {
            hash_group_replay_state(&mut hasher, group);
        }
        hasher.finalize().to_vec()
    }

    pub fn server_claims(&self) -> Vec<String> {
        let mut claims = self
            .entries
            .values()
            .filter(|group| group.enabled)
            .map(|group| match group.shared_key() {
                Some(key) => format!(
                    "{:032x}:{}",
                    group.id,
                    key.access_token(group.id)
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                ),
                None => format!("{:032x}", group.id),
            })
            .collect::<Vec<_>>();
        claims.sort();
        claims
    }

    pub fn active_receive_groups(&self) -> Vec<GroupId> {
        self.entries
            .values()
            .filter(|g| g.enabled)
            .map(|g| g.id)
            .collect()
    }

    pub fn auto_send_group(&self) -> Option<&Group> {
        self.entries
            .values()
            .find(|group| group.enabled && group.auto_send)
    }

    pub fn active_location_groups(&self) -> Vec<&Group> {
        self.entries
            .values()
            .filter(|group| group.enabled && group.location_send)
            .collect()
    }

    pub fn set_auto_send(&mut self, group_id: GroupId, enabled: bool) {
        if self.entries.len() == 1 {
            if let Some(group) = self.entries.values_mut().next() {
                group.auto_send = true;
            }
            return;
        }
        for group in self.entries.values_mut() {
            group.auto_send = enabled && group.id == group_id;
        }
    }

    pub fn send_group(&self, group_id: GroupId) -> Option<&Group> {
        self.entries
            .values()
            .find(|group| group.id == group_id && group.enabled)
    }

    pub fn receive_group(&self, group_id: GroupId) -> Option<&Group> {
        self.entries
            .values()
            .find(|group| group.id == group_id && group.enabled)
    }
}

fn hash_group_replay_state(hasher: &mut Sha256, group: &Group) {
    hasher.update(group.id.to_be_bytes());
    hasher.update((group.owner_device_id.len() as u64).to_be_bytes());
    hasher.update(group.owner_device_id.as_bytes());
    hasher.update(group.key_epoch.to_be_bytes());
    hasher.update(group.protocol.code().to_be_bytes());
    if let Some(key) = group.shared_key() {
        hasher.update([1]);
        hasher.update(key.id());
    } else {
        hasher.update([0]);
    }
    for member in group.members.values() {
        hasher.update((member.device_id.len() as u64).to_be_bytes());
        hasher.update(member.device_id.as_bytes());
        hasher.update(member.signing_public_key);
        hasher.update(member.encryption_public_key);
        hasher.update(member.joined_at.to_be_bytes());
        hasher.update([match member.role {
            MemberRole::Owner => 0,
            MemberRole::Admin => 1,
            MemberRole::Member => 2,
            MemberRole::Observer => 3,
        }]);
        hasher.update([match member.status {
            MemberStatus::Pending => 0,
            MemberStatus::Active => 1,
            MemberStatus::Revoked => 2,
        }]);
    }
}

#[cfg(test)]
mod tests {
    use super::{GROUP_NAME_MAX_CHARS, Groups, Identity};
    #[test]
    fn default_has_no_plaintext_public_group() {
        assert!(Groups::default().entries.is_empty());
    }

    #[test]
    fn auto_send_is_exclusive() {
        let mut groups = Groups::default();
        let mut identity = Identity::generate();
        let alpha = groups.add("Alpha", &mut identity).unwrap();
        let bravo = groups.add("Bravo", &mut identity).unwrap();
        groups.set_auto_send(alpha, true);
        groups.set_auto_send(bravo, true);

        assert_eq!(groups.auto_send_group().map(|group| group.id), Some(bravo));
        assert_eq!(
            groups
                .entries
                .values()
                .filter(|group| group.auto_send)
                .count(),
            1
        );
    }

    #[test]
    fn sole_group_is_locked_to_auto_send_and_second_group_clears_it() {
        let mut groups = Groups::default();
        let mut identity = Identity::generate();
        let alpha = groups.add("Alpha", &mut identity).unwrap();
        assert_eq!(groups.auto_send_group().map(|group| group.id), Some(alpha));

        groups.set_auto_send(alpha, false);
        assert_eq!(groups.auto_send_group().map(|group| group.id), Some(alpha));

        groups.add("Bravo", &mut identity).unwrap();
        assert!(groups.auto_send_group().is_none());
    }

    #[test]
    fn sending_requires_an_enabled_group() {
        let mut groups = Groups::default();
        let mut identity = Identity::generate();
        let alpha = groups.add("Alpha", &mut identity).unwrap();
        let group = groups.entries.get_mut("Alpha").unwrap();
        group.enabled = false;
        group.send = false;

        assert!(groups.send_group(alpha).is_none());
        groups.entries.get_mut("Alpha").unwrap().enabled = true;
        assert_eq!(groups.send_group(alpha).map(|group| group.id), Some(alpha));
    }

    #[test]
    fn rejects_group_names_over_the_protocol_limit() {
        let mut identity = Identity::generate();
        let mut groups = Groups::default();
        let error = groups
            .add("x".repeat(GROUP_NAME_MAX_CHARS + 1), &mut identity)
            .unwrap_err();
        assert!(error.to_string().contains("cannot exceed"));
        assert!(groups.entries.is_empty());
    }
}
