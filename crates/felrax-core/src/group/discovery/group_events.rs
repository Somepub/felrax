//! Signed, expiring join, leave, removal, deletion, and roster-request packets.
//!
//! Packet verification establishes the signer and validates event fields. The
//! receiving controller separately authorizes that signer against its local roster.

use super::presence::publish_packet;
use super::{INVITE_CLOCK_SKEW_SECONDS, OUTBOUND_INVITE_TTL_SECONDS, uuid_bytes};
use crate::{
    felrax_discovery::{GroupEvent, GroupEventType, SealedDiscovery, discovery_packet},
    group::{Group, GroupId, MemberStatus},
    profile::{Identity, ProfileStoreHandle, uid_for_public_key},
    time,
};
use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
use prost::Message;

impl GroupEvent {
    pub fn for_departure(identity: &Identity, group: &Group, now: u64) -> Self {
        let event_type = if group.owner_device_id == identity.device_id() {
            GroupEventType::GroupDeleted
        } else {
            GroupEventType::GroupMemberLeft
        };
        Self::signed(identity, group.id, event_type, None, now, None)
    }

    pub fn member_joined(
        profile_store: &ProfileStoreHandle,
        group_id: GroupId,
        invite_id: &str,
    ) -> anyhow::Result<()> {
        Self::publish_for_group(
            profile_store,
            group_id,
            GroupEventType::GroupJoined,
            Some(invite_id),
            None,
        )
    }

    pub fn member_left(
        profile_store: &ProfileStoreHandle,
        group_id: GroupId,
    ) -> anyhow::Result<()> {
        Self::publish_for_group(
            profile_store,
            group_id,
            GroupEventType::GroupMemberLeft,
            None,
            None,
        )
    }

    pub fn member_removed(
        profile_store: &ProfileStoreHandle,
        group_id: GroupId,
        target_device_id: &str,
    ) -> anyhow::Result<()> {
        Self::publish_for_group(
            profile_store,
            group_id,
            GroupEventType::GroupMemberRemoved,
            None,
            Some(target_device_id),
        )
    }

    pub fn group_deleted(
        profile_store: &ProfileStoreHandle,
        group_id: GroupId,
    ) -> anyhow::Result<()> {
        Self::publish_for_group(
            profile_store,
            group_id,
            GroupEventType::GroupDeleted,
            None,
            None,
        )
    }

    pub fn roster_request(
        profile_store: &ProfileStoreHandle,
        group_id: GroupId,
        target_device_id: &str,
    ) -> anyhow::Result<()> {
        Self::publish_for_group(
            profile_store,
            group_id,
            GroupEventType::GroupRosterRequest,
            None,
            Some(target_device_id),
        )
    }

    pub fn signed(
        identity: &Identity,
        group_id: GroupId,
        event_type: GroupEventType,
        invite_id: Option<&str>,
        now: u64,
        target_signing_public_key: Option<&[u8]>,
    ) -> Self {
        let mut event = Self {
            group_id: group_id.to_be_bytes().to_vec(),
            event_type: event_type.into(),
            sender_signing_public_key: identity.signing_public_key().to_vec(),
            occurred_at: now,
            expires_at: now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
            signature: Vec::new(),
            invite_id: invite_id.and_then(uuid_bytes).unwrap_or_default(),
            target_signing_public_key: target_signing_public_key.unwrap_or_default().to_vec(),
        };
        event.sign(identity);
        event
    }

    pub fn seal(self, group: &Group) -> anyhow::Result<discovery_packet::Body> {
        let targeted = !self.target_signing_public_key.is_empty();
        let body = discovery_packet::Body::GroupEvent(self);
        if targeted {
            SealedDiscovery::wrap(body)
        } else {
            SealedDiscovery::for_group(body, group)
        }
        .ok_or_else(|| anyhow::anyhow!("unable to seal group event"))
    }

    pub fn publish_sealed(body: discovery_packet::Body) -> anyhow::Result<()> {
        if !publish_packet(body) {
            anyhow::bail!("unable to publish group event");
        }
        Ok(())
    }

    pub fn verify(&self, now: u64) -> Option<(GroupId, String)> {
        let group_id = GroupId::from_be_bytes(self.group_id.as_slice().try_into().ok()?);
        let signing_key: [u8; 32] = self.sender_signing_public_key.as_slice().try_into().ok()?;
        let signature: [u8; 64] = self.signature.as_slice().try_into().ok()?;
        let event_type = GroupEventType::try_from(self.event_type).ok()?;
        if (event_type == GroupEventType::GroupJoined) == self.invite_id.is_empty()
            || matches!(
                event_type,
                GroupEventType::GroupMemberRemoved | GroupEventType::GroupRosterRequest
            ) != !self.target_signing_public_key.is_empty()
        {
            return None;
        }
        if event_type == GroupEventType::GroupEventUnspecified
            || self.occurred_at > now.saturating_add(INVITE_CLOCK_SKEW_SECONDS)
            || self.expires_at < now
            || self.expires_at > self.occurred_at.saturating_add(OUTBOUND_INVITE_TTL_SECONDS)
        {
            return None;
        }
        let mut signed = self.clone();
        signed.signature.clear();
        VerifyingKey::from_bytes(&signing_key)
            .ok()?
            .verify(&signed.encode_to_vec(), &Signature::from_bytes(&signature))
            .ok()?;
        Some((group_id, uid_for_public_key(&signing_key)))
    }

    fn publish_for_group(
        profile_store: &ProfileStoreHandle,
        group_id: GroupId,
        event_type: GroupEventType,
        invite_id: Option<&str>,
        target_device_id: Option<&str>,
    ) -> anyhow::Result<()> {
        let profile = profile_store.profile();
        let profile = profile.read();
        let identity = profile.identity.clone();
        let group = profile
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
            .ok_or_else(|| anyhow::anyhow!("group not found"))?;
        group
            .members
            .get(identity.device_id())
            .filter(|member| member.status == MemberStatus::Active)
            .ok_or_else(|| anyhow::anyhow!("local device is not an active group member"))?;
        if event_type == GroupEventType::GroupMemberRemoved
            && group
                .members
                .get(target_device_id.ok_or_else(|| anyhow::anyhow!("removed member missing"))?)
                .is_none_or(|member| member.device_id == identity.device_id())
        {
            anyhow::bail!("removed member does not exist");
        }
        if event_type == GroupEventType::GroupRosterRequest
            && !group
                .members
                .get(target_device_id.ok_or_else(|| anyhow::anyhow!("roster manager missing"))?)
                .is_some_and(|member| {
                    member.status == MemberStatus::Active && member.role.can_manage_members()
                })
        {
            anyhow::bail!("roster manager is not an active group administrator");
        }
        if matches!(
            event_type,
            GroupEventType::GroupMemberRemoved | GroupEventType::GroupDeleted
        ) && !group
            .members
            .get(identity.device_id())
            .is_some_and(|member| member.role.can_manage_members())
        {
            anyhow::bail!("local device cannot manage group members");
        }
        if event_type == GroupEventType::GroupDeleted
            && group.owner_device_id != identity.device_id()
        {
            anyhow::bail!("only the active group owner can delete a group");
        }
        let target_signing_public_key = target_device_id
            .and_then(|device_id| group.members.get(device_id))
            .map(|member| member.signing_public_key.to_vec());
        let body = Self::signed(
            &identity,
            group_id,
            event_type,
            invite_id,
            time::now_ts().seconds.max(0) as u64,
            target_signing_public_key.as_deref(),
        )
        .seal(group)?;
        drop(profile);
        Self::publish_sealed(body)
    }

    fn sign(&mut self, identity: &Identity) {
        self.sender_signing_public_key = identity.signing_public_key().to_vec();
        self.signature.clear();
        self.signature = identity.sign_bytes(&self.encode_to_vec()).to_vec();
    }
}
