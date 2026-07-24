use crate::group::{Group, GroupId};

use serde::{Deserialize, Serialize};

use std::collections::HashMap;

#[cfg(feature = "dev-group")]
const DEV_GROUP_NAME: &str = "Dev Group";
#[cfg(feature = "dev-group")]
const DEV_GROUP_PASSPHRASE: &str = "felrax-shared-development-group-v1";
#[cfg(feature = "dev-group")]
const DEV_GROUP_PIN: &str = "1337";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Groups {
    #[serde(default)]
    pub entries: HashMap<String, Group>,
}

impl Default for Groups {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }
}

impl Groups {
    /// Adds the deterministic cross-platform development group when the
    /// `dev-group` feature is enabled.
    pub fn ensure_dev_group(&mut self) {
        #[cfg(feature = "dev-group")]
        {
            let expected_id = Group::group_id(DEV_GROUP_NAME, DEV_GROUP_PASSPHRASE);
            if let Some(group) = self.entries.get_mut(DEV_GROUP_NAME)
                && group.id == expected_id
                && group.passphrase == DEV_GROUP_PASSPHRASE
            {
                group.pin = DEV_GROUP_PIN.to_owned();
                return;
            }

            self.entries.remove(DEV_GROUP_NAME);
            let id = self.add(DEV_GROUP_NAME, DEV_GROUP_PASSPHRASE);
            if let Some(group) = self.entries.get_mut(DEV_GROUP_NAME) {
                debug_assert_eq!(group.id, id);
                group.pin = DEV_GROUP_PIN.to_owned();
            }
        }
    }

    pub fn is_in_group(&self, group_id: GroupId) -> bool {
        self.entries.values().any(|g| g.id == group_id)
    }

    pub fn add(&mut self, name: impl Into<String>, passphrase: impl Into<String>) -> GroupId {
        let had_one_group = self.entries.len() == 1;
        let name = name.into();
        let passphrase = passphrase.into();
        let mut group = Group::new(&name, &passphrase);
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
        if self.entries.len() == 1 {
            if let Some(group) = self.entries.values_mut().next() {
                group.auto_send = true;
            }
        }
    }

    pub fn active_send_groups(&self) -> Vec<u32> {
        self.entries
            .values()
            .filter(|g| g.enabled && g.send)
            .map(|g| g.id)
            .collect()
    }

    pub fn active_receive_groups(&self) -> Vec<u32> {
        self.entries
            .values()
            .filter(|g| g.enabled && g.receive)
            .map(|g| g.id)
            .collect()
    }

    pub fn auto_send_group(&self) -> Option<&Group> {
        self.entries
            .values()
            .find(|group| group.enabled && group.send && group.auto_send)
    }

    pub fn active_location_groups(&self) -> Vec<&Group> {
        self.entries
            .values()
            .filter(|group| {
                group.enabled && group.send && group.location_send && !group.passphrase.is_empty()
            })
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
        self.entries.values().find(|group| {
            group.id == group_id && group.enabled && group.send && !group.passphrase.is_empty()
        })
    }

    /// Resolves a secure group for an explicit, user-confirmed one-off share.
    ///
    /// Unlike automatic publishing, an explicit share is allowed while the
    /// group's TX or general activity toggle is off.
    pub fn share_group(&self, group_id: GroupId) -> Option<&Group> {
        self.entries
            .values()
            .find(|group| group.id == group_id && !group.passphrase.is_empty())
    }

    pub fn receive_group(&self, group_id: GroupId) -> Option<&Group> {
        self.entries.values().find(|group| {
            group.id == group_id && group.enabled && group.receive && !group.passphrase.is_empty()
        })
    }

    pub fn remove_insecure_legacy_entries(&mut self) {
        self.entries
            .retain(|_, group| group.passphrase.chars().count() >= 16);
        for group in self.entries.values_mut() {
            if group.pin.len() != 4 || !group.pin.chars().all(|ch| ch.is_ascii_digit()) {
                group.pin = format!("{:04}", 1_000 + group.id % 9_000);
            }
        }
        if self.entries.len() == 1 {
            if let Some(group) = self.entries.values_mut().next() {
                group.auto_send = true;
            }
            return;
        }
        let mut found_auto_send = false;
        for group in self.entries.values_mut() {
            if group.auto_send && !found_auto_send {
                found_auto_send = true;
            } else {
                group.auto_send = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_has_no_plaintext_public_group() {
        assert!(Groups::default().entries.is_empty());
    }

    #[test]
    fn auto_send_is_exclusive() {
        let mut groups = Groups::default();
        let alpha = groups.add("Alpha", "correct horse battery staple");
        let bravo = groups.add("Bravo", "another sufficiently long passphrase");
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
        let alpha = groups.add("Alpha", "correct horse battery staple");
        assert_eq!(groups.auto_send_group().map(|group| group.id), Some(alpha));

        groups.set_auto_send(alpha, false);
        assert_eq!(groups.auto_send_group().map(|group| group.id), Some(alpha));

        groups.add("Bravo", "another sufficiently long passphrase");
        assert!(groups.auto_send_group().is_none());
    }

    #[test]
    fn explicit_share_does_not_require_tx_or_enabled_toggles() {
        let mut groups = Groups::default();
        let alpha = groups.add("Alpha", "correct horse battery staple");
        let group = groups.entries.get_mut("Alpha").unwrap();
        group.enabled = false;
        group.send = false;

        assert!(groups.send_group(alpha).is_none());
        assert_eq!(groups.share_group(alpha).map(|group| group.id), Some(alpha));
    }

    #[cfg(feature = "dev-group")]
    #[test]
    fn dev_group_is_deterministic_and_preserves_runtime_toggles() {
        let mut first = Groups::default();
        let mut second = Groups::default();
        first.ensure_dev_group();
        second.ensure_dev_group();

        let first_group = first.entries.get(DEV_GROUP_NAME).unwrap();
        let second_group = second.entries.get(DEV_GROUP_NAME).unwrap();
        assert_eq!(first_group.id, second_group.id);
        assert_eq!(first_group.passphrase, second_group.passphrase);
        assert_eq!(first_group.pin, DEV_GROUP_PIN);

        first.entries.get_mut(DEV_GROUP_NAME).unwrap().send = false;
        first.ensure_dev_group();
        assert!(!first.entries.get(DEV_GROUP_NAME).unwrap().send);
    }
}
