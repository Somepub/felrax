//! Discovery handling for group state.

mod group_events;
mod invites;
mod models;
mod presence;
mod registry;
mod sealed;
mod service;

#[cfg(test)]
mod tests;

use crate::{
    diagnostics::short_binary_id,
    envelope::random_message_id,
    felrax_discovery::{
        DeviceAnnouncement, DiscoveryPacket, GroupEvent, GroupInvite, GroupMemberSnapshot,
        GroupPresence as WireGroupPresence, InviteDecision, SealedDiscovery, StaticGroupKeyPackage,
        discovery_packet,
    },
    felrax_message::{
        DiscoveryPayload, Envelope, GroupMemberRole, GroupMemberStatus,
        GroupProtocol as WireGroupProtocol, Version, envelope,
    },
    group::{
        self, Group, GroupId, GroupMember, MemberRole, MemberStatus, SharedGroupKey,
        presence::{DEFAULT_PRESENCE_TTL_SECS, PRESENCE_REFRESH_INTERVAL_SECS},
    },
    network::bus::{NetworkBus, PublishDisposition},
    profile::{Groups, Identity, ProfileStoreHandle, uid_for_public_key},
    time,
};
use ed25519_dalek::{Signature, VerifyingKey};
pub(crate) use invites::publish_group_roster_to_device;
pub use invites::{
    InviteWorkflowSnapshot, accept_inbound_invite, accept_invite, announce, begin_static_invite,
    complete_outbound_invite, invite_workflow_pending, invite_workflow_snapshot,
    is_local_discovery_id, outbound_invite_retry_at, pending_inbound_invite_count,
    pending_inbound_invites, publish_group_roster, publish_invite_decision,
    register_local_discovery_id, remove, resolved_invite_decision, retry_outbound_invite,
    stage_inbound_invite, start_outbound_invite, take_inbound_invite, visible,
};
pub use models::{NearbyDevice, NearbyInviteRequest, OutboundInviteRetry, StaticKeyPackageData};
pub(crate) use models::{
    PendingOutboundInvite, group_audit_entry_from_proto, invite_timestamp_valid,
};
use parking_lot::Mutex;
pub(crate) use presence::{
    decode_presence_group_ids, group_presence_packets, member_fingerprint,
    observe_remote_announcement, verify_group_presence,
};
pub use registry::DiscoveryRegistry;
pub(crate) use registry::{
    capability_flags, device_from_announcement, uuid_bytes, uuid_string, valid_display_name,
};
use serde::{Deserialize, Serialize};
pub(crate) use service::RosterRevisionStatus;
pub use service::{DiscoveryService, DiscoveryServiceHandle};
use service::{ResolvedInvite, active_service};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const INVITE_DECISION_TTL_SECONDS: u64 = 60;
const OUTBOUND_INVITE_TTL_SECONDS: u64 = 600;
const INVITE_CLOCK_SKEW_SECONDS: u64 = 300;
const OUTBOUND_INVITE_MANUAL_RETRY_AFTER_SECONDS: u64 = 60;
const ANNOUNCEMENT_INTERVAL_SECONDS: u64 = 360;
const PRESENCE_GROUPS_PER_PACKET: usize = 16;
const CAPABILITY_NETWORK: u32 = 1 << 0;
const CAPABILITY_PRESENCE: u32 = 1 << 1;
const MAX_DISPLAY_NAME_BYTES: usize = 64;

pub(crate) fn request_group_roster(
    profile_store: &ProfileStoreHandle,
    service: &DiscoveryService,
    group_id: GroupId,
    now: u64,
) {
    if !service.allow_roster_request(group_id, now) {
        return;
    }

    let target_device_id = {
        let profile = profile_store.profile();
        let profile = profile.read();
        let local_device_id = profile.identity.device_id();
        profile
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
            .and_then(|group| {
                group
                    .members
                    .get(&group.owner_device_id)
                    .filter(|member| {
                        member.device_id != local_device_id
                            && member.status == MemberStatus::Active
                            && member.role.can_manage_members()
                    })
                    .or_else(|| {
                        group.members.values().find(|member| {
                            member.device_id != local_device_id
                                && member.status == MemberStatus::Active
                                && member.role.can_manage_members()
                        })
                    })
                    .map(|member| member.device_id.clone())
            })
    };

    let Some(target_device_id) = target_device_id else {
        log::debug!(
            "Unable to request group roster: no other active group admin group={}",
            group::display_group_id(group_id)
        );
        return;
    };

    if let Err(error) = GroupEvent::roster_request(profile_store, group_id, &target_device_id) {
        log::warn!(
            "Unable to request group roster group={}: {error}",
            group::display_group_id(group_id)
        );
    } else {
        log::debug!(
            "Requested full group roster group={} manager={}",
            group::display_group_id(group_id),
            short_binary_id(target_device_id.as_bytes())
        );
    }
}
