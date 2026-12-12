//! Models handling for group discovery.

use super::{
    BTreeMap, BTreeSet, Deserialize, DeviceAnnouncement, GroupInvite, GroupMember, GroupMemberRole,
    GroupMemberSnapshot, GroupMemberStatus, INVITE_CLOCK_SKEW_SECONDS, Identity, MemberRole,
    MemberStatus, OUTBOUND_INVITE_TTL_SECONDS, Serialize, Signature, StaticGroupKeyPackage,
    VerifyingKey, WireGroupProtocol, capability_flags, group, time, uid_for_public_key, uuid_bytes,
    valid_display_name,
};
use crate::felrax_message;
use ed25519_dalek::Verifier as _;
use prost::Message as _;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NearbyDevice {
    pub discovery_id: String,
    pub device_id: String,
    pub display_name: String,
    pub signing_public_key: [u8; 32],
    pub encryption_public_key: [u8; 32],
    pub capabilities: Vec<String>,
    pub expires_at: u64,
    #[serde(default)]
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StaticKeyPackageData {
    pub key_id: Vec<u8>,
    pub recipient_device_id: Vec<u8>,
    pub ephemeral_public_key: Vec<u8>,
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
    pub sender_signing_public_key: Vec<u8>,
    pub signature: Vec<u8>,
}

impl From<StaticGroupKeyPackage> for StaticKeyPackageData {
    fn from(p: StaticGroupKeyPackage) -> Self {
        Self {
            key_id: p.key_id,
            recipient_device_id: p.recipient_device_id,
            ephemeral_public_key: p.ephemeral_public_key,
            nonce: p.nonce,
            ciphertext: p.ciphertext,
            sender_signing_public_key: p.sender_signing_public_key,
            signature: p.signature,
        }
    }
}
impl From<StaticKeyPackageData> for StaticGroupKeyPackage {
    fn from(p: StaticKeyPackageData) -> Self {
        Self {
            key_id: p.key_id,
            recipient_device_id: p.recipient_device_id,
            ephemeral_public_key: p.ephemeral_public_key,
            nonce: p.nonce,
            ciphertext: p.ciphertext,
            sender_signing_public_key: p.sender_signing_public_key,
            signature: p.signature,
        }
    }
}

impl NearbyDevice {
    pub fn sign(&mut self, identity: &Identity) {
        self.signing_public_key = identity.signing_public_key();
        self.encryption_public_key = identity.encryption_public_key();
        self.signature = self
            .signing_bytes()
            .map(|bytes| identity.sign_bytes(&bytes).to_vec())
            .unwrap_or_default();
    }

    pub fn verify(&self) -> bool {
        if self.device_id != uid_for_public_key(&self.signing_public_key)
            || !valid_display_name(&self.display_name)
            || self.expires_at == 0
        {
            return false;
        }

        let Ok(key) = VerifyingKey::from_bytes(&self.signing_public_key) else {
            return false;
        };

        let Ok(signature): Result<[u8; 64], _> = self.signature.as_slice().try_into() else {
            return false;
        };

        self.signing_bytes().is_some_and(|bytes| {
            key.verify(&bytes, &Signature::from_bytes(&signature))
                .is_ok()
        })
    }

    fn signing_bytes(&self) -> Option<Vec<u8>> {
        Some(
            DeviceAnnouncement {
                discovery_id: uuid_bytes(&self.discovery_id)?,
                display_name: self.display_name.clone(),
                signing_public_key: self.signing_public_key.to_vec(),
                encryption_public_key: self.encryption_public_key.to_vec(),
                capability_flags: capability_flags(&self.capabilities),
                expires_at: self.expires_at,
                signature: Vec::new(),
            }
            .encode_to_vec(),
        )
    }

    pub(crate) fn to_proto(&self) -> Option<DeviceAnnouncement> {
        Some(DeviceAnnouncement {
            discovery_id: uuid_bytes(&self.discovery_id)?,
            display_name: self.display_name.clone(),
            signing_public_key: self.signing_public_key.to_vec(),
            encryption_public_key: self.encryption_public_key.to_vec(),
            capability_flags: capability_flags(&self.capabilities),
            expires_at: self.expires_at,
            signature: self.signature.clone(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NearbyInviteRequest {
    pub request_id: String,
    pub invite_id: String,
    pub discovery_id: String,

    #[serde(with = "crate::group::group_id_serde")]
    pub group_id: u128,

    pub welcome: Vec<u8>,
    pub group_name: String,
    pub owner_device_id: String,
    pub members: BTreeMap<String, GroupMember>,
    pub sender_device_id: String,
    pub sender_signing_public_key: [u8; 32],
    pub target_signing_public_key: [u8; 32],
    pub expires_at: u64,
    #[serde(default)]
    pub protocol: group::GroupProtocol,
    #[serde(default)]
    pub static_key_packages: Vec<StaticKeyPackageData>,

    /// A signed roster refresh for an already joined group. It is deliberately
    /// distinct from an invitation: no member is pending and no key package is
    /// transferred.
    #[serde(default)]
    pub roster_sync: bool,

    #[serde(default)]
    pub audit_log: Vec<group::GroupAuditEntry>,

    #[serde(default)]
    pub full_roster: bool,

    #[serde(default)]
    pub removed_device_ids: Vec<String>,

    #[serde(default)]
    pub roster_epoch: Vec<u8>,

    #[serde(default)]
    pub roster_revision: u64,

    #[serde(default)]
    pub signature: Vec<u8>,
}

impl NearbyInviteRequest {
    pub fn sign(&mut self, identity: &Identity) {
        self.sender_device_id = identity.device_id().to_owned();
        self.sender_signing_public_key = identity.signing_public_key();
        if self.expires_at == 0 {
            self.expires_at = time::now_ts().seconds.max(0) as u64 + OUTBOUND_INVITE_TTL_SECONDS;
        }
        self.signature = self
            .signing_bytes()
            .map(|bytes| identity.sign_bytes(&bytes).to_vec())
            .unwrap_or_default();
    }

    pub fn verify(&self) -> bool {
        let now = time::now_ts().seconds.max(0) as u64;
        if self.invite_id.is_empty()
            || !invite_timestamp_valid(self.expires_at, now)
            || self.group_name.is_empty()
            || self.group_name.len() > 64
        {
            return false;
        }
        if self.sender_device_id != uid_for_public_key(&self.sender_signing_public_key) {
            return false;
        }

        if self.roster_sync {
            let target_device_id = uid_for_public_key(&self.target_signing_public_key);
            let removed_ids = self.removed_device_ids.iter().collect::<BTreeSet<_>>();
            if removed_ids.len() != self.removed_device_ids.len()
                || self
                    .removed_device_ids
                    .iter()
                    .any(|device_id| device_id.is_empty() || device_id.len() > 128)
                || self.removed_device_ids.iter().any(|device_id| {
                    device_id == &self.sender_device_id
                        || device_id == &self.owner_device_id
                        || device_id == &target_device_id
                })
                || (self.full_roster && !self.removed_device_ids.is_empty())
                || self.roster_revision == 0
                || self.roster_epoch.len() != 16
            {
                return false;
            }
        } else if self.full_roster
            || !self.removed_device_ids.is_empty()
            || !self.roster_epoch.is_empty()
            || self.roster_revision != 0
        {
            return false;
        }

        let Some(sender) = self.members.get(&self.sender_device_id) else {
            return false;
        };

        if !sender.role.can_manage_members()
            || sender.status != MemberStatus::Active
            || sender.signing_public_key != self.sender_signing_public_key
            || if self.roster_sync {
                !self.members.values().any(|member| {
                    member.signing_public_key == self.target_signing_public_key
                        && member.status != MemberStatus::Pending
                })
            } else {
                !self.members.values().any(|member| {
                    member.signing_public_key == self.target_signing_public_key
                        && member.status == MemberStatus::Pending
                })
            }
            || !self.valid_members()
        {
            return false;
        }

        let Ok(key) = VerifyingKey::from_bytes(&self.sender_signing_public_key) else {
            return false;
        };

        let Ok(signature): Result<[u8; 64], _> = self.signature.as_slice().try_into() else {
            return false;
        };

        self.signing_bytes().is_some_and(|bytes| {
            key.verify(&bytes, &Signature::from_bytes(&signature))
                .is_ok()
        })
    }

    fn valid_members(&self) -> bool {
        let mut signing_keys = BTreeSet::new();
        let mut encryption_keys = BTreeSet::new();
        let mut owners = 0;
        for (device_id, member) in &self.members {
            if device_id != &member.device_id
                || device_id != &uid_for_public_key(&member.signing_public_key)
                || !valid_display_name(&member.display_name)
                || !signing_keys.insert(member.signing_public_key)
                || !encryption_keys.insert(member.encryption_public_key)
            {
                return false;
            }
            if member.role == MemberRole::Owner && member.status == MemberStatus::Active {
                owners += 1;
            }
        }
        owners == 1
            && self
                .members
                .get(&self.owner_device_id)
                .is_some_and(|member| {
                    member.role == MemberRole::Owner && member.status == MemberStatus::Active
                })
    }

    fn signing_bytes(&self) -> Option<Vec<u8>> {
        let mut proto = self.to_proto()?;
        proto.signature.clear();
        Some(proto.encode_to_vec())
    }

    pub(crate) fn to_proto(&self) -> Option<GroupInvite> {
        if self.roster_sync && !self.welcome.is_empty() {
            return None;
        }
        Some(GroupInvite {
            group_id: self.group_id.to_be_bytes().to_vec(),
            welcome: self.welcome.clone(),
            group_name: self.group_name.clone(),
            members: self
                .members
                .values()
                .map(|member| GroupMemberSnapshot {
                    display_name: member.display_name.clone(),
                    signing_public_key: member.signing_public_key.to_vec(),
                    encryption_public_key: member.encryption_public_key.to_vec(),
                    role: match member.role {
                        MemberRole::Owner => GroupMemberRole::GroupOwner,
                        MemberRole::Admin => GroupMemberRole::GroupAdmin,
                        MemberRole::Member => GroupMemberRole::GroupMember,
                        MemberRole::Observer => GroupMemberRole::GroupObserver,
                    }
                    .into(),
                    joined_at: member.joined_at,
                    invite_id: member.invite_id.clone().unwrap_or_default(),
                    last_seen: member.last_seen.unwrap_or_default(),
                    status: match member.status {
                        MemberStatus::Pending => GroupMemberStatus::GroupPending,
                        MemberStatus::Active => GroupMemberStatus::GroupActive,
                        MemberStatus::Revoked => GroupMemberStatus::GroupRevoked,
                    }
                    .into(),
                })
                .collect(),
            sender_signing_public_key: self.sender_signing_public_key.to_vec(),
            signature: self.signature.clone(),
            invite_id: uuid_bytes(&self.invite_id)?,
            expires_at: self.expires_at,
            target_signing_public_key: self.target_signing_public_key.to_vec(),
            protocol: match self.protocol {
                group::GroupProtocol::StaticGroupKey => WireGroupProtocol::StaticGroupKey.into(),
                group::GroupProtocol::TransportOnly => WireGroupProtocol::TransportOnly.into(),
            },
            static_key_packages: self
                .static_key_packages
                .clone()
                .into_iter()
                .map(Into::into)
                .collect(),
            roster_sync: self.roster_sync,
            audit_log: self
                .audit_log
                .iter()
                .map(group_audit_entry_to_proto)
                .collect(),
            full_roster: self.full_roster,
            removed_device_ids: self.removed_device_ids.clone(),
            roster_epoch: self.roster_epoch.clone(),
            roster_revision: self.roster_revision,
        })
    }
}

fn group_audit_entry_to_proto(entry: &group::GroupAuditEntry) -> felrax_message::GroupAuditEntry {
    felrax_message::GroupAuditEntry {
        id: entry.id.clone(),
        action: match entry.action {
            group::GroupAuditAction::MemberInvited => {
                felrax_message::GroupAuditAction::GroupMemberInvited.into()
            }
            group::GroupAuditAction::MemberRemoved => {
                felrax_message::GroupAuditAction::GroupMemberRemoved.into()
            }
            group::GroupAuditAction::MemberRoleChanged => {
                felrax_message::GroupAuditAction::GroupMemberRoleChanged.into()
            }
        },
        actor_device_id: entry.actor_device_id.clone(),
        actor_display_name: entry.actor_display_name.clone(),
        target_device_id: entry.target_device_id.clone(),
        target_display_name: entry.target_display_name.clone(),
        previous_role: entry
            .previous_role
            .map(member_role_to_proto)
            .unwrap_or_default()
            .into(),
        role: entry
            .role
            .map(member_role_to_proto)
            .unwrap_or_default()
            .into(),
        timestamp: entry.timestamp,
    }
}

fn member_role_to_proto(role: group::MemberRole) -> felrax_message::GroupMemberRole {
    match role {
        group::MemberRole::Owner => felrax_message::GroupMemberRole::GroupOwner,
        group::MemberRole::Admin => felrax_message::GroupMemberRole::GroupAdmin,
        group::MemberRole::Member => felrax_message::GroupMemberRole::GroupMember,
        group::MemberRole::Observer => felrax_message::GroupMemberRole::GroupObserver,
    }
}

pub(crate) fn group_audit_entry_from_proto(
    entry: felrax_message::GroupAuditEntry,
) -> Option<group::GroupAuditEntry> {
    let action = match felrax_message::GroupAuditAction::try_from(entry.action).ok()? {
        felrax_message::GroupAuditAction::GroupMemberInvited => {
            group::GroupAuditAction::MemberInvited
        }
        felrax_message::GroupAuditAction::GroupMemberRemoved => {
            group::GroupAuditAction::MemberRemoved
        }
        felrax_message::GroupAuditAction::GroupMemberRoleChanged => {
            group::GroupAuditAction::MemberRoleChanged
        }
        felrax_message::GroupAuditAction::Unspecified => return None,
    };
    let previous_role = if entry.previous_role == 0 {
        None
    } else {
        Some(member_role_from_proto(entry.previous_role)?)
    };
    let role = if entry.role == 0 {
        None
    } else {
        Some(member_role_from_proto(entry.role)?)
    };
    Some(group::GroupAuditEntry {
        id: entry.id,
        action,
        actor_device_id: entry.actor_device_id,
        actor_display_name: entry.actor_display_name,
        target_device_id: entry.target_device_id,
        target_display_name: entry.target_display_name,
        previous_role,
        role,
        timestamp: entry.timestamp,
    })
}

fn member_role_from_proto(value: i32) -> Option<group::MemberRole> {
    match felrax_message::GroupMemberRole::try_from(value).ok()? {
        felrax_message::GroupMemberRole::GroupOwner => Some(group::MemberRole::Owner),
        felrax_message::GroupMemberRole::GroupAdmin => Some(group::MemberRole::Admin),
        felrax_message::GroupMemberRole::GroupMember => Some(group::MemberRole::Member),
        felrax_message::GroupMemberRole::GroupObserver => Some(group::MemberRole::Observer),
        felrax_message::GroupMemberRole::Unspecified => None,
    }
}

pub(crate) fn invite_timestamp_valid(expires_at: u64, now: u64) -> bool {
    expires_at.saturating_add(INVITE_CLOCK_SKEW_SECONDS) >= now
        && expires_at
            <= now
                .saturating_add(OUTBOUND_INVITE_TTL_SECONDS)
                .saturating_add(INVITE_CLOCK_SKEW_SECONDS)
}

#[derive(Debug, Clone)]
pub(crate) struct PendingOutboundInvite {
    pub(crate) request: NearbyInviteRequest,
    pub(crate) expires_at: u64,
    pub(crate) manual_retry_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundInviteRetry {
    Sent,
    Waiting { retry_at: u64 },
    Expired,
    Missing,
    Failed,
}
