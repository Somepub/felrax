use std::{collections::BTreeMap, num::NonZeroU128};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use blake2::{Blake2s256, Digest as _};
use rand::{Rng as _, RngCore as _};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::{
    crypto::{open_xchacha, seal_xchacha, KEY_LEN, XNONCE_LEN},
    profile::Identity,
    time::now_ts,
};

pub mod discovery;
pub mod invite;
pub mod presence;

pub type GroupId = u128;
pub const UNSET: GroupId = 0;
pub const GROUP_ID_LEN: usize = 16;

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
    Active,
    Revoked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMember {
    pub device_id: String,
    pub display_name: String,
    pub signing_public_key: [u8; 32],
    pub encryption_public_key: [u8; 32],
    pub role: MemberRole,
    pub status: MemberStatus,
    pub joined_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
            revoked_at: None,
            last_seen: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberKeyPackage {
    pub device_id: String,
    pub epoch: u64,
    pub ephemeral_public_key: [u8; 32],
    pub nonce: [u8; XNONCE_LEN],
    pub ciphertext: Vec<u8>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MembershipError {
    #[error("device is not an active group administrator")]
    NotAuthorized,
    #[error("group member was not found")]
    MemberNotFound,
    #[error("the group owner cannot be removed")]
    CannotRemoveOwner,
    #[error("unable to protect the new group key")]
    KeyDistribution,
    #[error("this key update is not intended for this device")]
    WrongRecipient,
    #[error("invalid group key update")]
    InvalidKeyUpdate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    #[serde(default, rename = "passphrase", skip_serializing)]
    pub(crate) migrating_secret: String,
    #[serde(default)]
    pub traffic_key: String,
    #[serde(default = "initial_epoch")]
    pub key_epoch: u64,
    #[serde(default)]
    pub owner_device_id: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub members: BTreeMap<String, GroupMember>,
    #[serde(default)]
    #[zeroize(skip)]
    pub pending_key_packages: Vec<MemberKeyPackage>,
    #[serde(default)]
    #[zeroize(skip)]
    pub pending_invites: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[zeroize(skip)]
    pub membership_invite_id: Option<String>,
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
    pub fn new(name: &str, identity: &Identity) -> Self {
        Self::new_with_id(random_group_id(), name, identity)
    }

    pub fn new_with_id(id: GroupId, name: &str, identity: &Identity) -> Self {
        let owner = GroupMember::from_identity(identity, MemberRole::Owner);
        let owner_device_id = owner.device_id.clone();
        Self {
            id: if id == UNSET { random_group_id() } else { id },
            name: name.to_owned(),
            migrating_secret: String::new(),
            traffic_key: Self::generate_secret(),
            key_epoch: 1,
            owner_device_id,
            members: BTreeMap::from([(owner.device_id.clone(), owner)]),
            pending_key_packages: Vec::new(),
            pending_invites: BTreeMap::new(),
            membership_invite_id: None,
            receive: true,
            send: true,
            enabled: true,
            auto_send: false,
            location_send: false,
        }
    }

    pub fn generate_secret() -> String {
        let mut secret = [0u8; KEY_LEN];
        rand::rng().fill_bytes(&mut secret);
        URL_SAFE_NO_PAD.encode(secret)
    }

    pub fn generate_pin() -> String {
        format!("{:08}", rand::rng().random_range(10_000_000..100_000_000))
    }

    pub fn encryption_secret(&self) -> &str {
        &self.traffic_key
    }

    pub fn migrate_credentials(&mut self, identity: &Identity) -> bool {
        let mut changed = false;
        if self.traffic_key.is_empty() && !self.migrating_secret.is_empty() {
            self.traffic_key = std::mem::take(&mut self.migrating_secret);
            changed = true;
        }
        if self.traffic_key.is_empty() {
            self.traffic_key = Self::generate_secret();
            changed = true;
        }
        if self.key_epoch == 0 {
            self.key_epoch = 1;
            changed = true;
        }
        if self.members.is_empty() {
            let owner = GroupMember::from_identity(identity, MemberRole::Owner);
            self.owner_device_id = owner.device_id.clone();
            self.members.insert(owner.device_id.clone(), owner);
            changed = true;
        }
        self.migrating_secret.zeroize();
        changed
    }

    pub fn add_or_update_member(&mut self, member: GroupMember) {
        self.members.insert(member.device_id.clone(), member);
    }

    pub fn remove_member(
        &mut self,
        actor_device_id: &str,
        member_device_id: &str,
    ) -> Result<Vec<MemberKeyPackage>, MembershipError> {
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
        self.rotate_for_active_members()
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

    pub fn rotate_for_active_members(&mut self) -> Result<Vec<MemberKeyPackage>, MembershipError> {
        self.traffic_key = Self::generate_secret();
        self.key_epoch = self.key_epoch.saturating_add(1).max(1);
        let packages = self
            .members
            .values()
            .filter(|member| member.status == MemberStatus::Active)
            .map(|member| self.key_package_for(member))
            .collect::<Result<Vec<_>, _>>()?;
        self.pending_key_packages.clone_from(&packages);
        Ok(packages)
    }

    fn key_package_for(&self, member: &GroupMember) -> Result<MemberKeyPackage, MembershipError> {
        let mut ephemeral_bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut ephemeral_bytes);
        let ephemeral = StaticSecret::from(ephemeral_bytes);
        let ephemeral_public_key = PublicKey::from(&ephemeral).to_bytes();
        let shared = ephemeral.diffie_hellman(&PublicKey::from(member.encryption_public_key));
        let key = distribution_key(shared.as_bytes(), self.id, self.key_epoch);
        let aad = distribution_aad(self.id, self.key_epoch, &member.device_id);
        let (nonce, ciphertext) = seal_xchacha(&key, self.traffic_key.as_bytes(), &aad)
            .map_err(|_| MembershipError::KeyDistribution)?;
        Ok(MemberKeyPackage {
            device_id: member.device_id.clone(),
            epoch: self.key_epoch,
            ephemeral_public_key,
            nonce,
            ciphertext,
        })
    }

    pub fn apply_key_package(
        &mut self,
        package: &MemberKeyPackage,
        identity: &Identity,
    ) -> Result<(), MembershipError> {
        if package.device_id != identity.device_id() {
            return Err(MembershipError::WrongRecipient);
        }
        if package.epoch <= self.key_epoch {
            return Err(MembershipError::InvalidKeyUpdate);
        }
        let shared = identity
            .encryption_private_key()
            .diffie_hellman(&PublicKey::from(package.ephemeral_public_key));
        let key = distribution_key(shared.as_bytes(), self.id, package.epoch);
        let aad = distribution_aad(self.id, package.epoch, &package.device_id);
        let plaintext = Zeroizing::new(
            open_xchacha(&key, &package.nonce, &package.ciphertext, &aad)
                .map_err(|_| MembershipError::InvalidKeyUpdate)?,
        );
        let traffic_key =
            std::str::from_utf8(&plaintext).map_err(|_| MembershipError::InvalidKeyUpdate)?;
        if traffic_key.is_empty() {
            return Err(MembershipError::InvalidKeyUpdate);
        }
        self.traffic_key = traffic_key.to_owned();
        self.key_epoch = package.epoch;
        crate::envelope::forget_group_key(self.id);
        Ok(())
    }

    pub fn pending_key_packages(&self) -> Vec<MemberKeyPackage> {
        self.pending_key_packages.clone()
    }
}

fn distribution_key(shared: &[u8], group_id: GroupId, epoch: u64) -> [u8; KEY_LEN] {
    let mut digest = Blake2s256::new();
    digest.update(b"felrax-group-key-distribution-v1");
    digest.update(shared);
    digest.update(group_id.to_be_bytes());
    digest.update(epoch.to_be_bytes());
    digest.finalize().into()
}

fn distribution_aad(group_id: GroupId, epoch: u64, device_id: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(24 + device_id.len());
    aad.extend_from_slice(&group_id.to_be_bytes());
    aad.extend_from_slice(&epoch.to_be_bytes());
    aad.extend_from_slice(device_id.as_bytes());
    aad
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_with_same_name_still_have_independent_credentials() {
        let identity = Identity::generate();
        let first = Group::new("Alpha", &identity);
        let second = Group::new("Alpha", &identity);
        assert_ne!(first.id, second.id);
        assert_ne!(first.traffic_key, second.traffic_key);
        assert_eq!(first.members[identity.device_id()].role, MemberRole::Owner);
    }

    #[test]
    fn removal_rotates_key_for_retained_devices_only() {
        let owner = Identity::generate();
        let retained = Identity::generate();
        let removed = Identity::generate();
        let mut group = Group::new("Alpha", &owner);
        group.add_or_update_member(GroupMember::from_identity(&retained, MemberRole::Member));
        group.add_or_update_member(GroupMember::from_identity(&removed, MemberRole::Member));
        let old_key = group.traffic_key.clone();
        let packages = group
            .remove_member(owner.device_id(), removed.device_id())
            .unwrap();
        assert_eq!(group.pending_key_packages(), packages);
        assert_ne!(group.traffic_key, old_key);
        assert!(packages
            .iter()
            .all(|package| package.device_id != removed.device_id()));
        let mut retained_group = group.clone();
        retained_group.key_epoch -= 1;
        retained_group.traffic_key = old_key;
        let package = packages
            .iter()
            .find(|p| p.device_id == retained.device_id())
            .unwrap();
        retained_group
            .apply_key_package(package, &retained)
            .unwrap();
        assert_eq!(retained_group.traffic_key, group.traffic_key);
    }

    #[test]
    fn pending_key_packages_survive_reads_and_rotation_replaces_the_old_epoch() {
        let owner = Identity::generate();
        let member = Identity::generate();
        let mut group = Group::new("Alpha", &owner);
        group.add_or_update_member(GroupMember::from_identity(&member, MemberRole::Member));

        let first = group.rotate_for_active_members().unwrap();
        assert_eq!(group.pending_key_packages(), first);
        assert_eq!(group.pending_key_packages(), first);

        let second = group.rotate_for_active_members().unwrap();
        assert!(second.iter().all(|package| package.epoch > first[0].epoch));
        assert_eq!(group.pending_key_packages(), second);
    }

    #[test]
    fn stored_passphrase_is_migrated_once_and_not_serialized_again() {
        let identity = Identity::generate();
        let mut group: Group = serde_json::from_value(serde_json::json!({
            "id": 42,
            "name": "Alpha",
            "passphrase": "existing-secret",
            "receive": true,
            "send": true,
            "enabled": true
        }))
        .unwrap();
        assert!(group.migrate_credentials(&identity));
        assert_eq!(group.traffic_key, "existing-secret");
        let saved = serde_json::to_string(&group).unwrap();
        assert!(!saved.contains("passphrase"));
        assert_eq!(group.members[identity.device_id()].role, MemberRole::Owner);
    }
}
