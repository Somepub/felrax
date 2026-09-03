use std::{collections::BTreeMap, num::NonZeroU128};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{profile::Identity, time::now_ts};

pub mod discovery;
pub mod mls;
pub mod presence;
pub mod static_key;

pub type GroupId = u128;
pub const UNSET: GroupId = 0;
pub const GROUP_ID_LEN: usize = 16;
pub const GROUP_NAME_MAX_CHARS: usize = 48;

impl GroupProtocol {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mls => "MLS",
            Self::StaticGroupKey => "Shared key (AES-128-GCM)",
            Self::TransportOnly => "Transport passthrough",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Mls => "Ordered ratcheting group encryption",
            Self::StaticGroupKey => "Independent packets with one shared group key",
            Self::TransportOnly => "No Felrax group encryption; transport handles security",
        }
    }

    pub const fn compact_label(self) -> &'static str {
        match self {
            Self::Mls => "MLS",
            Self::StaticGroupKey => "AES-GCM",
            Self::TransportOnly => "Transport",
        }
    }
}

pub fn validate_group_name(name: &str) -> anyhow::Result<&str> {
    let name = name.trim();
    anyhow::ensure!(!name.is_empty(), "group name cannot be empty");
    anyhow::ensure!(
        name.chars().count() <= GROUP_NAME_MAX_CHARS,
        "group name cannot exceed {GROUP_NAME_MAX_CHARS} characters"
    );
    Ok(name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemberRole {
    Owner,
    Admin,
    Member,
    Observer,
}

impl MemberRole {
    pub fn can_manage_members(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemberStatus {
    Pending,
    Active,
    Revoked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupProtocol {
    Mls,
    StaticGroupKey,
    TransportOnly,
}

impl Default for GroupProtocol {
    fn default() -> Self {
        Self::Mls
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupProtocolConfig {
    #[serde(default = "default_true")]
    pub mls: bool,
    #[serde(default = "default_true")]
    pub static_group_key: bool,
    #[serde(default = "default_true")]
    pub transport_only: bool,
}

const fn default_true() -> bool {
    true
}

impl Default for GroupProtocolConfig {
    fn default() -> Self {
        Self {
            mls: true,
            static_group_key: true,
            transport_only: true,
        }
    }
}

impl GroupProtocolConfig {
    pub fn allows(self, protocol: GroupProtocol) -> bool {
        match protocol {
            GroupProtocol::Mls => self.mls,
            GroupProtocol::StaticGroupKey => self.static_group_key,
            GroupProtocol::TransportOnly => self.transport_only,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupMember {
    #[serde(alias = "device_id")]
    pub device_id: String,
    #[serde(alias = "display_name")]
    pub display_name: String,
    #[serde(alias = "signing_public_key")]
    pub signing_public_key: [u8; 32],
    #[serde(alias = "encryption_public_key")]
    pub encryption_public_key: [u8; 32],
    pub role: MemberRole,
    pub status: MemberStatus,
    #[serde(alias = "joined_at")]
    pub joined_at: u64,
    #[serde(default, alias = "invite_id", skip_serializing_if = "Option::is_none")]
    pub invite_id: Option<String>,
    #[serde(default, alias = "revoked_at", skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<u64>,
    #[serde(default, alias = "last_seen", skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<u64>,
}

impl GroupMember {
    pub fn from_identity(identity: &Identity, role: MemberRole) -> Self {
        Self {
            device_id: identity.device_id().to_owned(),
            display_name: identity.callsign.clone(),
            signing_public_key: identity.signing_public_key(),
            encryption_public_key: identity.encryption_public_key(),
            role,
            status: MemberStatus::Active,
            joined_at: now_ts().seconds.max(0) as u64,
            invite_id: None,
            revoked_at: None,
            last_seen: None,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MembershipError {
    #[error("device is not an active group administrator")]
    NotAuthorized,
    #[error("group member was not found")]
    MemberNotFound,
    #[error("the group owner cannot be removed")]
    CannotRemoveOwner,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    #[serde(default = "initial_epoch")]
    pub key_epoch: u64,
    #[serde(default)]
    #[zeroize(skip)]
    pub protocol: GroupProtocol,
    #[serde(default)]
    pub static_group_key: Option<[u8; 16]>,
    #[serde(default)]
    pub owner_device_id: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub members: BTreeMap<String, GroupMember>,
    pub receive: bool,
    pub send: bool,
    pub enabled: bool,
    #[serde(default)]
    pub auto_send: bool,
    #[serde(default)]
    pub location_send: bool,
}

fn initial_epoch() -> u64 {
    1
}

impl Group {
    #[cfg(test)]
    pub(crate) fn new(name: &str, identity: &Identity) -> Self {
        Self::new_with_protocol(random_group_id(), name, identity, GroupProtocol::Mls)
    }

    pub(crate) fn new_with_protocol(
        id: GroupId,
        name: &str,
        identity: &Identity,
        protocol: GroupProtocol,
    ) -> Self {
        let owner = GroupMember::from_identity(identity, MemberRole::Owner);
        let owner_device_id = owner.device_id.clone();
        let static_group_key = (protocol == GroupProtocol::StaticGroupKey)
            .then(crate::group::static_key::generate_key);
        Self {
            id: if id == UNSET { random_group_id() } else { id },
            name: name.to_owned(),
            protocol,
            key_epoch: 1,
            static_group_key,
            owner_device_id,
            members: BTreeMap::from([(owner.device_id.clone(), owner)]),
            receive: true,
            send: true,
            enabled: true,
            auto_send: false,
            location_send: false,
        }
    }

    pub fn static_key(&self) -> Option<&[u8; 16]> {
        self.static_group_key.as_ref()
    }

    pub fn add_or_update_member(&mut self, member: GroupMember) {
        self.members.insert(member.device_id.clone(), member);
    }

    pub fn activate_identity_member(&mut self, identity: &Identity, role: MemberRole) {
        let device_id = identity.device_id();
        let signing_public_key = identity.signing_public_key();
        self.members.retain(|member_device_id, member| {
            member_device_id == device_id || member.signing_public_key != signing_public_key
        });
        self.add_or_update_member(GroupMember::from_identity(identity, role));
    }

    pub fn remove_member(
        &mut self,
        actor_device_id: &str,
        member_device_id: &str,
    ) -> Result<(), MembershipError> {
        let actor = self
            .members
            .get(actor_device_id)
            .ok_or(MembershipError::NotAuthorized)?;
        if actor.status != MemberStatus::Active || !actor.role.can_manage_members() {
            return Err(MembershipError::NotAuthorized);
        }
        if member_device_id == self.owner_device_id {
            return Err(MembershipError::CannotRemoveOwner);
        }
        let removed = self
            .members
            .get_mut(member_device_id)
            .ok_or(MembershipError::MemberNotFound)?;
        removed.status = MemberStatus::Revoked;
        removed.revoked_at = Some(now_ts().seconds.max(0) as u64);
        Ok(())
    }

    pub fn set_member_role(
        &mut self,
        actor_device_id: &str,
        member_device_id: &str,
        role: MemberRole,
    ) -> Result<(), MembershipError> {
        let actor = self
            .members
            .get(actor_device_id)
            .ok_or(MembershipError::NotAuthorized)?;
        if actor.status != MemberStatus::Active || actor.role != MemberRole::Owner {
            return Err(MembershipError::NotAuthorized);
        }
        if member_device_id == self.owner_device_id || role == MemberRole::Owner {
            return Err(MembershipError::CannotRemoveOwner);
        }
        let member = self
            .members
            .get_mut(member_device_id)
            .ok_or(MembershipError::MemberNotFound)?;
        if member.status != MemberStatus::Active {
            return Err(MembershipError::MemberNotFound);
        }
        member.role = role;
        Ok(())
    }
}

pub fn random_group_id() -> GroupId {
    rand::random::<NonZeroU128>().get()
}

pub fn encode_group_id(id: GroupId) -> Vec<u8> {
    id.to_be_bytes().to_vec()
}

pub fn decode_group_id(bytes: &[u8]) -> Option<GroupId> {
    let bytes: [u8; GROUP_ID_LEN] = bytes.try_into().ok()?;
    Some(GroupId::from_be_bytes(bytes))
}

pub fn display_group_id(id: GroupId) -> String {
    format!("{id:032x}")
}

/// JSON representation for group IDs at plugin and browser boundaries.
/// JavaScript numbers cannot exactly represent a 128-bit MLS group ID.
pub mod group_id_serde {
    use serde::{Deserialize as _, Deserializer, Serializer, de::Error as _};

    use super::{GroupId, display_group_id};

    pub fn serialize<S>(group_id: &GroupId, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&display_group_id(*group_id))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<GroupId, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        u128::from_str_radix(value.trim_start_matches("0x"), 16)
            .map_err(|_| D::Error::custom("invalid hexadecimal group ID"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_member_accepts_persisted_snake_case_fields() {
        let identity = Identity::generate();
        let value = serde_json::json!({
            "device_id": identity.device_id(),
            "display_name": identity.callsign,
            "signing_public_key": identity.signing_public_key(),
            "encryption_public_key": identity.encryption_public_key(),
            "role": "member",
            "status": "active",
            "joined_at": 1
        });
        let member: GroupMember = serde_json::from_value(value).unwrap();
        assert_eq!(member.device_id, identity.device_id());
    }

    #[test]
    fn groups_with_same_name_still_have_independent_ids() {
        let identity = Identity::generate();
        let first = Group::new("Alpha", &identity);
        let second = Group::new("Alpha", &identity);
        assert_ne!(first.id, second.id);
        assert_eq!(first.members[identity.device_id()].role, MemberRole::Owner);
    }

    #[test]
    fn removal_marks_member_revoked() {
        let owner = Identity::generate();
        let removed = Identity::generate();
        let mut group = Group::new("Alpha", &owner);
        group.add_or_update_member(GroupMember::from_identity(&removed, MemberRole::Member));
        group
            .remove_member(owner.device_id(), removed.device_id())
            .unwrap();
        assert_eq!(
            group.members[removed.device_id()].status,
            MemberStatus::Revoked
        );
    }

    #[test]
    fn activating_identity_removes_stale_pending_alias() {
        let owner = Identity::generate();
        let joined = Identity::generate();
        let mut group = Group::new("Alpha", &owner);
        let mut pending = GroupMember::from_identity(&joined, MemberRole::Member);
        pending.device_id = "stale-device-alias".to_owned();
        pending.status = MemberStatus::Pending;
        pending.invite_id = Some("invite".to_owned());
        group.add_or_update_member(pending);

        group.activate_identity_member(&joined, MemberRole::Member);

        assert!(!group.members.contains_key("stale-device-alias"));
        let member = &group.members[joined.device_id()];
        assert_eq!(member.status, MemberStatus::Active);
        assert_eq!(member.invite_id, None);
    }
}
