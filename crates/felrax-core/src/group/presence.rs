//! Presence handling for group state.

use super::{GroupId, GroupMember, MemberStatus};
use crate::profile;
use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PRESENCE_REFRESH_INTERVAL_SECS: u64 = 5 * 60;
pub const PRESENCE_LIVE_WINDOW_SECS: u64 = 6 * 60;
pub const PRESENCE_OFFLINE_AFTER_SECS: u64 = 15 * 60;
pub const DEFAULT_PRESENCE_TTL_SECS: u64 = 11 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupPresence {
    #[serde(with = "super::group_id_serde")]
    pub group_id: GroupId,
    pub device_id: String,
    pub display_name: String,
    pub capabilities: Vec<String>,
    pub app_version: String,
    pub observed_at: u64,
    pub expires_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite_id: Option<String>,
    pub signing_public_key: [u8; 32],
    pub encryption_public_key: [u8; 32],
    #[serde(default)]
    pub signature: Vec<u8>,
}

impl GroupPresence {
    pub fn active_at(&self, now: u64) -> bool {
        now <= self.expires_at
    }

    pub fn sign(&mut self, identity: &profile::Identity) {
        self.signing_public_key = identity.signing_public_key();
        self.encryption_public_key = identity.encryption_public_key();
        self.signature = identity.sign_bytes(&self.signing_bytes()).to_vec();
    }

    pub fn verify(&self) -> bool {
        let Ok(key) = VerifyingKey::from_bytes(&self.signing_public_key) else {
            return false;
        };
        let Ok(signature): Result<[u8; 64], _> = self.signature.as_slice().try_into() else {
            return false;
        };
        key.verify(&self.signing_bytes(), &Signature::from_bytes(&signature))
            .is_ok()
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.signature.clear();
        serde_json::to_vec(&unsigned).unwrap_or_default()
    }
}

#[derive(Debug, Default)]
pub struct PresenceRegistry {
    entries: BTreeMap<(GroupId, String), GroupPresence>,
}

impl PresenceRegistry {
    pub fn observe(&mut self, presence: GroupPresence, member: Option<&GroupMember>) -> bool {
        if member.is_none_or(|member| member.status != MemberStatus::Active) {
            return false;
        }
        self.entries
            .insert((presence.group_id, presence.device_id.clone()), presence);
        true
    }

    pub fn active(&mut self, group_id: GroupId, now: u64) -> Vec<GroupPresence> {
        self.entries.retain(|_, presence| presence.active_at(now));
        self.entries
            .values()
            .filter(|presence| presence.group_id == group_id)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{GroupPresence, profile};
    #[test]
    fn presence_is_bound_to_device_identity_and_contents() {
        let identity = profile::Identity::generate();
        let mut presence = GroupPresence {
            group_id: 42,
            device_id: identity.device_id().to_owned(),
            display_name: identity.callsign.clone(),
            capabilities: vec!["network".to_owned()],
            app_version: "1.0.0".to_owned(),
            observed_at: 10,
            expires_at: 100,
            invite_id: None,
            signing_public_key: [0; 32],
            encryption_public_key: [0; 32],
            signature: Vec::new(),
        };
        presence.sign(&identity);
        assert!(presence.verify());
        presence.display_name.push_str(" tampered");
        assert!(!presence.verify());
    }

    #[test]
    fn group_id_uses_a_string_on_json_boundaries() {
        let group_id = u128::MAX - 42;
        let json = serde_json::to_value(GroupPresence {
            group_id,
            device_id: "device".to_owned(),
            display_name: "Device".to_owned(),
            capabilities: Vec::new(),
            app_version: "test".to_owned(),
            observed_at: 1,
            expires_at: 2,
            invite_id: None,
            signing_public_key: [0; 32],
            encryption_public_key: [0; 32],
            signature: Vec::new(),
        })
        .unwrap();
        assert_eq!(json["groupId"], format!("{group_id:032x}"));
    }
}
