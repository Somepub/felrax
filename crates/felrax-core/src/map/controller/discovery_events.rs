//! Authorize discovery changes against local membership before applying group state.
//!
//! Roster snapshots and deltas, lifecycle notifications, and invite decisions meet
//! here. A valid discovery signature alone does not grant membership-management rights.

use super::*;
use crate::{
    felrax_discovery, network::monitor::NetworkIngressSource, notifications, platform, profile,
};

fn merge_group_roster<'a>(
    existing: &mut group::Group,
    members: impl Iterator<Item = &'a group::GroupMember>,
    sender_device_id: &str,
) -> usize {
    let owner_device_id = existing.owner_device_id.clone();
    let mut added = 0;
    for member in members {
        let Some(previous) = existing.members.get(&member.device_id) else {
            existing.add_or_update_member(member.clone());
            added += 1;
            continue;
        };
        if member.joined_at < previous.joined_at
            || (member.joined_at == previous.joined_at
                && previous.status == group::MemberStatus::Revoked
                && member.status != group::MemberStatus::Revoked)
            || (member.joined_at == previous.joined_at
                && previous.status == group::MemberStatus::Active
                && member.status == group::MemberStatus::Pending)
        {
            continue;
        }
        let mut updated = member.clone();
        if previous.signing_public_key == updated.signing_public_key
            && previous.status == group::MemberStatus::Active
            && updated.status == group::MemberStatus::Active
        {
            updated.live_until = previous.live_until;
        }
        if sender_device_id != owner_device_id && updated.role != previous.role {
            updated.role = previous.role;
        }
        existing.add_or_update_member(updated);
    }
    added
}

impl MapController {
    // TODO:: refactor this
    pub(super) fn receive_discovery(
        &mut self,
        payload: &DiscoveryPayload,
        source: NetworkIngressSource,
    ) -> Result<ControllerResult, MapError> {
        let packet = match DiscoveryPacket::decode(payload.packet.as_slice()) {
            Ok(packet) => packet,

            Err(error) => {
                log::warn!("Dropping malformed discovery packet: {}", error);

                return Ok(ControllerResult::unchanged());
            }
        };

        if packet.version != 1 {
            log::warn!(
                "Dropping unsupported discovery packet version={}",
                packet.version
            );

            return Ok(ControllerResult::unchanged());
        }

        let Some(body) = packet.body else {
            return Ok(ControllerResult::unchanged());
        };

        match body {
            discovery_packet::Body::GroupEvent(event) => {
                let now = now_ts().seconds.max(0) as u64;
                let Some((group_id, sender_device_id)) = event.verify(now) else {
                    log::warn!("Dropping invalid or expired group event");
                    return Ok(ControllerResult::unchanged());
                };
                let Ok(event_type) = felrax_discovery::GroupEventType::try_from(event.event_type)
                else {
                    return Ok(ControllerResult::unchanged());
                };
                if event_type == felrax_discovery::GroupEventType::GroupJoined
                    && let Some(invite_id) = discovery::uuid_string(&event.invite_id)
                {
                    self.discovery.complete_outbound_invite(&invite_id);
                }
                if event_type == felrax_discovery::GroupEventType::GroupRosterRequest {
                    let local_device_id = self.profile.read().identity.device_id().to_owned();
                    let local_signing_public_key =
                        self.profile.read().identity.signing_public_key();
                    let requester_status = {
                        let profile = self.profile.read();
                        profile
                            .groups
                            .entries
                            .values()
                            .find(|group| group.id == group_id)
                            .and_then(|existing| {
                                let requester = existing
                                    .members
                                    .get(&sender_device_id)
                                    .filter(|member| {
                                        member.signing_public_key.as_slice()
                                            == event.sender_signing_public_key.as_slice()
                                    })
                                    .map(|member| (member.status, member.invite_id.is_some()));
                                let requester_is_known =
                                    requester.is_some_and(|(status, has_invite)| {
                                        status == group::MemberStatus::Active
                                            || (status == group::MemberStatus::Pending
                                                && has_invite)
                                    });
                                let local_authorized = existing
                                    .members
                                    .get(&local_device_id)
                                    .is_some_and(|member| {
                                        member.status == group::MemberStatus::Active
                                            && member.role.can_manage_members()
                                    });
                                let addressed_to_local = event.target_signing_public_key.as_slice()
                                    == local_signing_public_key.as_slice();
                                if requester_is_known && local_authorized && addressed_to_local {
                                    requester.map(|(status, _)| status)
                                } else {
                                    None
                                }
                            })
                    };
                    let (requester_is_group_member, requester_was_promoted) = match requester_status
                    {
                        Some(group::MemberStatus::Active) => (true, false),
                        Some(group::MemberStatus::Pending) => {
                            let promoted = self.profile_store.edit(|profile| {
                                let Some(member) = profile
                                    .groups
                                    .entries
                                    .values_mut()
                                    .find(|group| group.id == group_id)
                                    .and_then(|group| group.members.get_mut(&sender_device_id))
                                else {
                                    return false;
                                };
                                if member.status != group::MemberStatus::Pending
                                    || member.invite_id.is_none()
                                    || member.signing_public_key.as_slice()
                                        != event.sender_signing_public_key.as_slice()
                                {
                                    return false;
                                }
                                member.status = group::MemberStatus::Active;
                                member.invite_id = None;
                                member.last_seen = Some(event.occurred_at);
                                true
                            });
                            (promoted, promoted)
                        }
                        _ => (false, false),
                    };
                    if requester_is_group_member
                        && self
                            .discovery
                            .allow_roster_response(group_id, &sender_device_id, now)
                    {
                        let result = if requester_was_promoted {
                            let targeted = discovery::publish_group_roster_to_device(
                                &self.profile_store,
                                group_id,
                                &sender_device_id,
                                now,
                            );
                            let others =
                                discovery::publish_group_roster(&self.profile_store, group_id, now);
                            targeted.and(others)
                        } else {
                            discovery::publish_group_roster_to_device(
                                &self.profile_store,
                                group_id,
                                &sender_device_id,
                                now,
                            )
                        };
                        if let Err(error) = result {
                            log::warn!(
                                "Unable to publish requested group roster group={}: {error}",
                                display_group_id(group_id)
                            );
                        }
                    }
                    return Ok(ControllerResult {
                        map_changed: false,
                        ui_changed: requester_was_promoted,
                    });
                }
                let changed = self.profile_store.edit(|profile| {
                    let Some(existing) = profile
                        .groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                    else {
                        return None;
                    };
                    let Some(sender) = existing.members.get(&sender_device_id) else {
                        return None;
                    };
                    if sender.signing_public_key.as_slice()
                        != event.sender_signing_public_key.as_slice()
                    {
                        return None;
                    }
                    match event_type {
                        felrax_discovery::GroupEventType::GroupJoined => {
                            let invite_id = discovery::uuid_string(&event.invite_id)?;
                            let member = existing.members.get_mut(&sender_device_id)?;
                            if member.status != group::MemberStatus::Pending
                                || member.invite_id.as_deref() != Some(invite_id.as_str())
                            {
                                return None;
                            }
                            member.status = group::MemberStatus::Active;
                            member.invite_id = None;
                            member.last_seen = Some(event.occurred_at);
                            Some((false, false, existing.name.clone()))
                        }
                        felrax_discovery::GroupEventType::GroupMemberLeft => {
                            if sender.status != group::MemberStatus::Active
                                || sender_device_id == existing.owner_device_id
                            {
                                return None;
                            }
                            let member = existing.members.get_mut(&sender_device_id)?;
                            member.status = group::MemberStatus::Revoked;
                            member.revoked_at = Some(event.occurred_at);
                            Some((false, false, existing.name.clone()))
                        }
                        felrax_discovery::GroupEventType::GroupMemberRemoved => {
                            if sender.status != group::MemberStatus::Active
                                || !sender.role.can_manage_members()
                            {
                                return None;
                            }
                            let target_key: [u8; 32] =
                                event.target_signing_public_key.as_slice().try_into().ok()?;
                            let target_device_id = profile::uid_for_public_key(&target_key);
                            let group_name = existing.name.clone();
                            if target_device_id == existing.owner_device_id {
                                return None;
                            }
                            let target = existing.members.get_mut(&target_device_id)?;
                            target.status = group::MemberStatus::Revoked;
                            target.revoked_at = Some(event.occurred_at);
                            if target_device_id == profile.identity.device_id() {
                                profile
                                    .group_notifications
                                    .push(profile::GroupNotification {
                                        id: uuid::Uuid::new_v4().to_string(),
                                        group_id: display_group_id(group_id),
                                        group_name: group_name.clone(),
                                        title: "Removed from group".to_owned(),
                                        body: format!("You were removed from group {group_name}"),
                                        created_at: now,
                                        read: false,
                                    });
                                profile.groups.remove(&group_name);
                                Some((true, false, group_name))
                            } else {
                                Some((false, false, group_name))
                            }
                        }
                        felrax_discovery::GroupEventType::GroupDeleted => {
                            if sender.status != group::MemberStatus::Active
                                || sender_device_id != existing.owner_device_id
                            {
                                return None;
                            }
                            let group_name = existing.name.clone();
                            profile
                                .group_notifications
                                .push(profile::GroupNotification {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    group_id: display_group_id(group_id),
                                    group_name: group_name.clone(),
                                    title: "Group deleted".to_owned(),
                                    body: format!("The owner deleted group {group_name}"),
                                    created_at: now,
                                    read: false,
                                });
                            profile.groups.remove(&group_name);
                            Some((true, true, group_name))
                        }
                        felrax_discovery::GroupEventType::GroupRosterRequest => None,
                        felrax_discovery::GroupEventType::GroupEventUnspecified => None,
                    }
                });
                let Some((remove_local_group, group_deleted, group_name)) = changed else {
                    return Ok(ControllerResult::unchanged());
                };
                let target_device_id =
                    <[u8; 32]>::try_from(event.target_signing_public_key.as_slice())
                        .ok()
                        .map(|key| profile::uid_for_public_key(&key));
                let (sender_callsign, target_callsign) = {
                    let profile = self.profile.read();
                    let group = profile
                        .groups
                        .entries
                        .values()
                        .find(|group| group.id == group_id);
                    let callsign = |device_id: &str| {
                        group
                            .and_then(|group| group.members.get(device_id))
                            .map(|member| member.display_name.trim().to_owned())
                            .filter(|name| !name.is_empty())
                    };
                    (
                        callsign(&sender_device_id).unwrap_or_else(|| "A group member".to_owned()),
                        target_device_id
                            .as_deref()
                            .and_then(callsign)
                            .unwrap_or_else(|| "A group member".to_owned()),
                    )
                };
                if remove_local_group
                    && self
                        .profile
                        .read()
                        .settings
                        .notifications
                        .allows(notifications::NotificationKind::GroupChange)
                    && let Some(context) = platform::try_get_platform_context()
                {
                    let title = if group_deleted {
                        "Group deleted"
                    } else {
                        "Removed from group"
                    };
                    let body = if group_deleted {
                        format!("The owner deleted group {group_name}")
                    } else {
                        format!("You were removed from group {group_name}")
                    };
                    context
                        .notifications
                        .publish(notifications::NotificationEvent {
                            id: format!(
                                "group:event:{}:{}",
                                display_group_id(group_id),
                                event.occurred_at
                            ),
                            kind: notifications::NotificationKind::GroupChange,
                            title: title.to_owned(),
                            body,
                            created_at: event.occurred_at,
                        });
                }
                if !remove_local_group
                    && matches!(
                        event_type,
                        felrax_discovery::GroupEventType::GroupJoined
                            | felrax_discovery::GroupEventType::GroupMemberLeft
                            | felrax_discovery::GroupEventType::GroupMemberRemoved
                    )
                    && sender_device_id != self.profile.read().identity.device_id()
                    && self
                        .profile
                        .read()
                        .settings
                        .notifications
                        .allows(notifications::NotificationKind::GroupChange)
                    && let Some(context) = platform::try_get_platform_context()
                {
                    let (title, body) = match event_type {
                        felrax_discovery::GroupEventType::GroupJoined => (
                            "Group membership changed".to_owned(),
                            format!("{sender_callsign} joined {group_name}"),
                        ),
                        felrax_discovery::GroupEventType::GroupMemberLeft => (
                            "Group membership changed".to_owned(),
                            format!("{sender_callsign} left {group_name}"),
                        ),
                        felrax_discovery::GroupEventType::GroupMemberRemoved => (
                            "Group membership changed".to_owned(),
                            format!(
                                "{target_callsign} was removed from {group_name} by {sender_callsign}"
                            ),
                        ),
                        _ => unreachable!(),
                    };
                    context
                        .notifications
                        .publish(notifications::NotificationEvent {
                            id: format!(
                                "group:change:{}:{}",
                                display_group_id(group_id),
                                event.occurred_at
                            ),
                            kind: notifications::NotificationKind::GroupChange,
                            title,
                            body,
                            created_at: event.occurred_at,
                        });
                }
                let local_is_manager = {
                    let profile = self.profile.read();
                    profile
                        .groups
                        .entries
                        .values()
                        .find(|group| group.id == group_id)
                        .and_then(|group| group.members.get(profile.identity.device_id()))
                        .is_some_and(|member| {
                            member.status == group::MemberStatus::Active
                                && member.role.can_manage_members()
                        })
                };
                if event_type == felrax_discovery::GroupEventType::GroupJoined && local_is_manager {
                    if let Err(error) = discovery::publish_group_roster_to_device(
                        &self.profile_store,
                        group_id,
                        &sender_device_id,
                        now,
                    ) {
                        log::warn!(
                            "Unable to publish full roster to joined member group={}: {error}",
                            display_group_id(group_id)
                        );
                    }
                    if let Err(error) =
                        discovery::publish_group_roster(&self.profile_store, group_id, now)
                    {
                        log::warn!(
                            "Unable to publish roster after group member joined group={}: {error}",
                            display_group_id(group_id)
                        );
                    }
                }
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
            discovery_packet::Body::InviteDecision(decision) => {
                let now = now_ts().seconds.max(0) as u64;
                if !decision.verify(now) {
                    log::warn!("Dropping invalid or expired invite decision");
                    return Ok(ControllerResult::unchanged());
                }
                let Some(group_id) = group::decode_group_id(&decision.group_id) else {
                    return Ok(ControllerResult::unchanged());
                };
                let Some(invite_id) = decision.invite_id() else {
                    return Ok(ControllerResult::unchanged());
                };
                self.discovery.complete_outbound_invite(&invite_id);
                let Some(device_id) = decision.sender_device_id() else {
                    return Ok(ControllerResult::unchanged());
                };
                let transition = self.profile_store.edit(|profile| {
                    let Some(existing) = profile
                        .groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                    else {
                        return None;
                    };
                    let Some(member) = existing.members.get_mut(&device_id) else {
                        return None;
                    };
                    if member.status != group::MemberStatus::Pending
                        || member.invite_id.as_deref() != Some(invite_id.as_str())
                        || member.signing_public_key.as_slice()
                            != decision.signing_public_key.as_slice()
                    {
                        return None;
                    }
                    member.invite_id = None;
                    if decision.accepted {
                        member.status = group::MemberStatus::Active;
                        member.last_seen = Some(decision.decided_at);
                        Some(true)
                    } else {
                        member.status = group::MemberStatus::Revoked;
                        member.revoked_at = Some(decision.decided_at);
                        Some(true)
                    }
                });

                let Some(changed) = transition else {
                    return Ok(ControllerResult::unchanged());
                };
                if let Err(error) =
                    discovery::publish_group_roster(&self.profile_store, group_id, now)
                {
                    log::debug!(
                        "Unable to publish group roster after invite decision group={}: {error}",
                        display_group_id(group_id)
                    );
                }
                if decision.accepted {
                    let identity = self.profile.read().identity.clone();
                    let _ = self
                        .discovery
                        .publish_group_presence(&identity, group_id, now);
                }
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: changed,
                })
            }

            discovery_packet::Body::Presence(presence) => {
                if source != NetworkIngressSource::Stream {
                    return Ok(ControllerResult::unchanged());
                }
                let now = now_ts().seconds.max(0) as u64;
                let Some(group_ids) = discovery::decode_presence_group_ids(&presence) else {
                    log::warn!("Dropping group presence with invalid group IDs");
                    return Ok(ControllerResult::unchanged());
                };
                let Ok(member_id): Result<[u8; 8], _> = presence.member_id.as_slice().try_into()
                else {
                    log::warn!("Dropping group presence with invalid member ID");
                    return Ok(ControllerResult::unchanged());
                };
                if presence.expires_at < now {
                    log::trace!("Ignoring expired group presence");
                    return Ok(ControllerResult::unchanged());
                }
                if presence.observed_at > now.saturating_add(30) {
                    log::warn!("Dropping group presence from a clock over 30 seconds ahead");
                    return Ok(ControllerResult::unchanged());
                }
                if presence.expires_at
                    > presence
                        .observed_at
                        .saturating_add(DEFAULT_PRESENCE_TTL_SECS)
                {
                    log::warn!("Dropping group presence with an invalid lifetime");
                    return Ok(ControllerResult::unchanged());
                }
                let (members, roster_refresh_groups) = {
                    let profile = self.profile.read();
                    let mut members = Vec::new();
                    let mut roster_refresh_groups = Vec::new();
                    for group_id in group_ids {
                        let Some(group) = profile
                            .groups
                            .entries
                            .values()
                            .find(|group| group.id == group_id)
                        else {
                            log::debug!(
                                "Ignoring group presence for unknown group group={} member={}",
                                display_group_id(group_id),
                                short_binary_id(&member_id)
                            );
                            continue;
                        };
                        let matches = group
                            .members
                            .values()
                            .filter(|member| {
                                member.status == MemberStatus::Active
                                    && discovery::member_fingerprint(&member.signing_public_key)
                                        == member_id
                            })
                            .collect::<Vec<_>>();
                        match matches.as_slice() {
                            [member] => members.push((group_id, (*member).clone())),
                            [] => {
                                log::debug!(
                                    "Ignoring group presence for unknown member group=\"{}\" ({}) member={}",
                                    group.name,
                                    display_group_id(group_id),
                                    short_binary_id(&member_id)
                                );
                                roster_refresh_groups.push(group_id);
                            }
                            _ => log::warn!(
                                "Ignoring group presence with ambiguous member ID group=\"{}\" ({}) member={}",
                                group.name,
                                display_group_id(group_id),
                                short_binary_id(&member_id)
                            ),
                        }
                    }
                    (members, roster_refresh_groups)
                };
                for group_id in roster_refresh_groups {
                    discovery::request_group_roster(
                        &self.profile_store,
                        &self.discovery,
                        group_id,
                        now,
                    );
                }
                let Some((_, signer)) = members.first() else {
                    return Ok(ControllerResult::unchanged());
                };
                if members
                    .iter()
                    .any(|(_, member)| member.signing_public_key != signer.signing_public_key)
                    || !discovery::verify_group_presence(&presence, &signer.signing_public_key)
                {
                    log::warn!("Dropping group presence with invalid signature");
                    return Ok(ControllerResult::unchanged());
                }
                let ui_changed = members
                    .into_iter()
                    .fold(false, |changed, (group_id, member)| {
                        let member_changed = self
                            .observe_group_member_activity(
                                group_id,
                                &member.device_id,
                                member.signing_public_key,
                                discovery::valid_display_name(&presence.display_name)
                                    .then_some(presence.display_name.as_str()),
                                presence.observed_at,
                            )
                            .unwrap_or(false);
                        changed || member_changed
                    });
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed,
                })
            }

            discovery_packet::Body::Invite(invite) => {
                let now = now_ts().seconds.max(0) as u64;
                let group_bytes: [u8; 16] = match invite.group_id.as_slice().try_into() {
                    Ok(group_id) => group_id,

                    Err(_) => {
                        log::warn!("Dropping discovery invite with invalid group ID");

                        return Ok(ControllerResult::unchanged());
                    }
                };

                let group_id = u128::from_be_bytes(group_bytes);
                let already_joined = self.profile.read().groups.is_in_group(group_id);
                let Some(invite_id) = discovery::uuid_string(&invite.invite_id) else {
                    log::warn!("Dropping discovery invite with invalid invite ID");
                    return Ok(ControllerResult::unchanged());
                };
                let Ok(target_signing_public_key): Result<[u8; 32], _> =
                    invite.target_signing_public_key.as_slice().try_into()
                else {
                    log::warn!("Dropping discovery invite with invalid target identity");
                    return Ok(ControllerResult::unchanged());
                };
                if target_signing_public_key != self.profile.read().identity.signing_public_key() {
                    return Ok(ControllerResult::unchanged());
                }
                if !discovery::invite_timestamp_valid(invite.expires_at, now) {
                    log::warn!(
                        "Dropping discovery invite outside validity window expires_at={} now={} delta={}s",
                        invite.expires_at,
                        now,
                        i128::from(invite.expires_at) - i128::from(now)
                    );
                    return Ok(ControllerResult::unchanged());
                }
                let sender_signing_public_key: [u8; 32] =
                    match invite.sender_signing_public_key.as_slice().try_into() {
                        Ok(key) => key,
                        Err(_) => {
                            log::warn!("Dropping discovery invite with invalid sender signing key");
                            return Ok(ControllerResult::unchanged());
                        }
                    };
                let sender_device_id = uid_for_public_key(&sender_signing_public_key);
                let mut members = std::collections::BTreeMap::<String, group::GroupMember>::new();

                for member in invite.members {
                    let signing_public_key: [u8; 32] = match member.signing_public_key.try_into() {
                        Ok(key) => key,

                        Err(_) => {
                            log::warn!(
                                "Dropping discovery invite with invalid \
                                         member signing key"
                            );

                            return Ok(ControllerResult::unchanged());
                        }
                    };

                    let encryption_public_key: [u8; 32] =
                        match member.encryption_public_key.try_into() {
                            Ok(key) => key,

                            Err(_) => {
                                log::warn!(
                                    "Dropping discovery invite with invalid \
                                         member encryption key"
                                );

                                return Ok(ControllerResult::unchanged());
                            }
                        };

                    let role = match GroupMemberRole::try_from(member.role).ok() {
                        Some(GroupMemberRole::GroupOwner) => group::MemberRole::Owner,
                        Some(GroupMemberRole::GroupAdmin) => group::MemberRole::Admin,
                        Some(GroupMemberRole::GroupMember) => group::MemberRole::Member,
                        Some(GroupMemberRole::GroupObserver) => group::MemberRole::Observer,
                        _ => {
                            log::warn!("Dropping discovery invite with invalid member role");
                            return Ok(ControllerResult::unchanged());
                        }
                    };

                    let device_id = uid_for_public_key(&signing_public_key);
                    let status = match GroupMemberStatus::try_from(member.status).ok() {
                        Some(GroupMemberStatus::GroupPending) => group::MemberStatus::Pending,
                        Some(GroupMemberStatus::GroupActive) => group::MemberStatus::Active,
                        Some(GroupMemberStatus::GroupRevoked) => group::MemberStatus::Revoked,
                        _ => {
                            log::warn!("Dropping discovery invite with invalid member status");
                            return Ok(ControllerResult::unchanged());
                        }
                    };

                    members.insert(
                        device_id.clone(),
                        group::GroupMember {
                            device_id,
                            display_name: member.display_name,
                            signing_public_key,
                            encryption_public_key,
                            role,
                            status,
                            joined_at: member.joined_at,
                            invite_id: (status == group::MemberStatus::Pending).then(|| {
                                if member.invite_id.is_empty() {
                                    invite_id.clone()
                                } else {
                                    member.invite_id.clone()
                                }
                            }),
                            revoked_at: None,
                            last_seen: (member.last_seen > 0).then_some(member.last_seen),
                            live_until: None,
                        },
                    );
                }

                let owners = members
                    .values()
                    .filter(|member| {
                        member.role == group::MemberRole::Owner
                            && member.status == group::MemberStatus::Active
                    })
                    .map(|member| member.device_id.clone())
                    .collect::<Vec<_>>();
                let [owner_device_id] = owners.as_slice() else {
                    log::warn!("Dropping discovery invite without exactly one active owner");
                    return Ok(ControllerResult::unchanged());
                };
                let protocol = match GroupProtocol::try_from(invite.protocol).ok() {
                    Some(GroupProtocol::StaticGroupKey) => group::GroupProtocol::StaticGroupKey,
                    Some(GroupProtocol::TransportOnly) => group::GroupProtocol::TransportOnly,
                    _ => {
                        log::warn!("Dropping discovery invite with unsupported group protocol");
                        return Ok(ControllerResult::unchanged());
                    }
                };
                let Some(audit_log) = invite
                    .audit_log
                    .into_iter()
                    .map(discovery::group_audit_entry_from_proto)
                    .collect::<Option<Vec<_>>>()
                else {
                    log::warn!("Dropping discovery invite with invalid group audit entry");
                    return Ok(ControllerResult::unchanged());
                };
                let request = discovery::NearbyInviteRequest {
                    request_id: invite_id.clone(),
                    invite_id,
                    discovery_id: String::new(),
                    group_id,
                    welcome: invite.welcome,
                    group_name: invite.group_name,
                    owner_device_id: owner_device_id.clone(),
                    members,
                    sender_device_id,
                    sender_signing_public_key,
                    target_signing_public_key,
                    expires_at: invite.expires_at,
                    protocol,
                    static_key_packages: invite
                        .static_key_packages
                        .into_iter()
                        .map(Into::into)
                        .collect(),
                    roster_sync: invite.roster_sync,
                    audit_log,
                    full_roster: invite.full_roster,
                    removed_device_ids: invite.removed_device_ids,
                    roster_epoch: invite.roster_epoch,
                    roster_revision: invite.roster_revision,
                    signature: invite.signature,
                };

                if !request.verify() {
                    log::warn!(
                        "Dropping discovery invite group={} \
                             because signature verification failed",
                        display_group_id(group_id)
                    );

                    return Ok(ControllerResult::unchanged());
                }

                if request.roster_sync
                    && request.target_signing_public_key
                        != self.profile.read().identity.signing_public_key()
                {
                    return Ok(ControllerResult::unchanged());
                }

                if request.roster_sync && !already_joined {
                    log::debug!(
                        "Ignoring group roster sync for non-member group={} target={}",
                        display_group_id(group_id),
                        self.profile.read().identity.device_id()
                    );
                    return Ok(ControllerResult::unchanged());
                }

                let full_roster = request.roster_sync && request.full_roster;
                let roster_revision = if request.roster_sync && request.roster_revision > 0 {
                    let Ok(epoch) = <[u8; 16]>::try_from(request.roster_epoch.as_slice()) else {
                        return Ok(ControllerResult::unchanged());
                    };
                    Some((
                        request.sender_signing_public_key,
                        epoch,
                        request.roster_revision,
                        full_roster,
                    ))
                } else {
                    None
                };
                if request.roster_sync && request.roster_revision > 0 {
                    let authorized_sender = {
                        let profile = self.profile.read();
                        profile
                            .groups
                            .entries
                            .values()
                            .find(|group| group.id == group_id)
                            .and_then(|group| group.members.get(&request.sender_device_id))
                            .is_some_and(|member| {
                                member.status == group::MemberStatus::Active
                                    && member.role.can_manage_members()
                                    && member.signing_public_key
                                        == request.sender_signing_public_key
                            })
                    };
                    if !authorized_sender {
                        return Ok(ControllerResult::unchanged());
                    }
                    let Some((sender_key, epoch, revision, full_roster)) = roster_revision else {
                        return Ok(ControllerResult::unchanged());
                    };
                    let revision_status = self.discovery.check_roster_revision(
                        group_id,
                        sender_key,
                        epoch,
                        revision,
                        full_roster,
                    );
                    if revision_status == discovery::RosterRevisionStatus::Duplicate {
                        return Ok(ControllerResult::unchanged());
                    }
                    if revision_status == discovery::RosterRevisionStatus::Gap {
                        if self.discovery.allow_roster_request(group_id, now)
                            && let Err(error) = felrax_discovery::GroupEvent::roster_request(
                                &self.profile_store,
                                group_id,
                                &request.sender_device_id,
                            )
                        {
                            log::warn!(
                                "Unable to request group roster group={}: {error}",
                                display_group_id(group_id)
                            );
                        }
                        return Ok(ControllerResult::unchanged());
                    }
                }

                if already_joined {
                    let local_device_id = self.profile.read().identity.device_id().to_owned();
                    let existing_member_ids = self
                        .profile
                        .read()
                        .groups
                        .entries
                        .values()
                        .find(|group| group.id == group_id)
                        .map(|group| group.members.keys().cloned().collect::<BTreeSet<_>>())
                        .unwrap_or_default();
                    let added_member_ids = request
                        .members
                        .values()
                        .filter(|member| {
                            (request.roster_sync
                                || member.invite_id.as_deref() == Some(request.invite_id.as_str()))
                                && !existing_member_ids.contains(&member.device_id)
                        })
                        .map(|member| member.device_id.as_str())
                        .collect::<BTreeSet<_>>();
                    let added_at = request
                        .audit_log
                        .iter()
                        .filter(|entry| {
                            entry.action == group::GroupAuditAction::MemberInvited
                                && added_member_ids.contains(entry.target_device_id.as_str())
                        })
                        .map(|entry| entry.timestamp)
                        .max()
                        .or_else(|| {
                            request
                                .members
                                .values()
                                .filter(|member| {
                                    added_member_ids.contains(member.device_id.as_str())
                                })
                                .map(|member| member.joined_at)
                                .max()
                        })
                        .unwrap_or(0);
                    let removed_at = request
                        .audit_log
                        .iter()
                        .filter(|entry| {
                            entry.action == group::GroupAuditAction::MemberRemoved
                                && entry.target_device_id == local_device_id
                        })
                        .map(|entry| entry.timestamp)
                        .max()
                        .unwrap_or(0);
                    let update = self.profile_store.edit(|profile| {
                        let Some(existing) = profile
                            .groups
                            .entries
                            .values_mut()
                            .find(|group| group.id == group_id)
                        else {
                            return None;
                        };
                        let sender_authorized = existing
                            .members
                            .get(&request.sender_device_id)
                            .is_some_and(|member| {
                                member.status == group::MemberStatus::Active
                                    && member.role.can_manage_members()
                                    && member.signing_public_key
                                        == request.sender_signing_public_key
                            });
                        if !sender_authorized {
                            return None;
                        }
                        let group_name = existing.name.clone();
                        let members = request.members.values().filter(|member| {
                            request.roster_sync
                                || member.invite_id.as_deref() == Some(request.invite_id.as_str())
                        });
                        let added_member_names = members
                            .clone()
                            .filter(|member| !existing.members.contains_key(&member.device_id))
                            .map(|member| member.display_name.clone())
                            .collect::<Vec<_>>();
                        let added_members =
                            merge_group_roster(existing, members, &request.sender_device_id);
                        if request.roster_sync {
                            for device_id in &request.removed_device_ids {
                                existing.members.remove(device_id);
                            }
                        }
                        if !request.audit_log.is_empty() {
                            existing.audit_log = request.audit_log.clone();
                        }
                        let removed_from_group = existing
                            .members
                            .get(&local_device_id)
                            .is_some_and(|member| member.status == group::MemberStatus::Revoked);
                        if removed_from_group {
                            profile
                                .group_notifications
                                .push(profile::GroupNotification {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    group_id: display_group_id(existing.id),
                                    group_name: group_name.clone(),
                                    title: "Removed from group".to_owned(),
                                    body: format!("You were removed from group {group_name}"),
                                    created_at: now,
                                    read: false,
                                });
                            profile.groups.remove(&group_name);
                        }
                        Some((
                            !removed_from_group,
                            group_name,
                            removed_from_group,
                            added_members,
                            added_member_names,
                        ))
                    });
                    let Some((
                        changed,
                        group_name,
                        removed_from_group,
                        added_members,
                        added_member_names,
                    )) = update
                    else {
                        return Ok(ControllerResult::unchanged());
                    };
                    if let Some((sender_key, epoch, revision, full_roster)) = roster_revision {
                        self.discovery.record_roster_revision(
                            group_id,
                            sender_key,
                            epoch,
                            revision,
                            full_roster,
                        );
                    }
                    if removed_from_group {
                        if self
                            .profile
                            .read()
                            .settings
                            .notifications
                            .allows(notifications::NotificationKind::GroupChange)
                            && let Some(context) = platform::try_get_platform_context()
                        {
                            context
                                .notifications
                                .publish(notifications::NotificationEvent {
                                    id: format!(
                                        "group:removed:{}:{removed_at}",
                                        display_group_id(group_id),
                                    ),
                                    kind: notifications::NotificationKind::GroupChange,
                                    title: "Removed from group".to_owned(),
                                    body: format!("You were removed from group {group_name}"),
                                    created_at: removed_at,
                                });
                        }
                        return Ok(ControllerResult {
                            map_changed: false,
                            ui_changed: true,
                        });
                    }
                    if changed {
                        if added_members > 0
                            && self
                                .profile
                                .read()
                                .settings
                                .notifications
                                .allows(notifications::NotificationKind::GroupChange)
                            && let Some(context) = platform::try_get_platform_context()
                        {
                            context
                                .notifications
                                .publish(notifications::NotificationEvent {
                                    id: format!(
                                        "group:members:{}:{added_at}",
                                        display_group_id(group_id),
                                    ),
                                    kind: notifications::NotificationKind::GroupChange,
                                    title: "Group membership changed".to_owned(),
                                    body: if added_member_names.is_empty() {
                                        format!("New members joined {group_name}")
                                    } else if added_members == 1 {
                                        format!(
                                            "{} was added to {group_name}",
                                            added_member_names[0]
                                        )
                                    } else {
                                        format!(
                                            "{} were added to {group_name}",
                                            added_member_names.join(", ")
                                        )
                                    },
                                    created_at: added_at,
                                });
                        }
                        if let Some((resolved_group_id, accepted)) = self
                            .discovery
                            .resolved_invite_decision(&request.invite_id, now)
                        {
                            let identity = self.profile.read().identity.clone();
                            self.discovery.publish_invite_decision(
                                &identity,
                                &request.invite_id,
                                resolved_group_id,
                                accepted,
                                now,
                            );
                        }
                        log::debug!(
                            "Updated existing group roster from authorized invite group={}",
                            display_group_id(group_id)
                        );
                        return Ok(ControllerResult {
                            map_changed: false,
                            ui_changed: true,
                        });
                    }
                    return Ok(ControllerResult::unchanged());
                }

                self.profile_store.edit(|profile| {
                    let Some(existing) = profile
                        .groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                    else {
                        return false;
                    };
                    let sender_authorized = existing
                        .members
                        .get(&request.sender_device_id)
                        .is_some_and(|member| {
                            member.status == group::MemberStatus::Active
                                && member.role.can_manage_members()
                                && member.signing_public_key == request.sender_signing_public_key
                        });
                    if !sender_authorized {
                        return false;
                    }
                    for member in request.members.values().filter(|member| {
                        member.invite_id.as_deref() == Some(request.invite_id.as_str())
                    }) {
                        existing.add_or_update_member(member.clone());
                    }
                    true
                });

                log::trace!(
                    "Staging discovery invite group=\"{}\" id={} \
                         sender={}",
                    request.group_name,
                    display_group_id(group_id),
                    request.sender_device_id
                );
                let invite_id = request.invite_id.clone();
                self.discovery
                    .stage_inbound_invite(request, now_ts().seconds.max(0) as u64);
                if let Some((resolved_group_id, accepted)) = self
                    .discovery
                    .resolved_invite_decision(&invite_id, now_ts().seconds.max(0) as u64)
                {
                    let identity = self.profile.read().identity.clone();
                    self.discovery.publish_invite_decision(
                        &identity,
                        &invite_id,
                        resolved_group_id,
                        accepted,
                        now_ts().seconds.max(0) as u64,
                    );
                }
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            discovery_packet::Body::Announcement(announcement) => {
                if discovery::device_from_announcement(announcement).is_none() {
                    return Ok(ControllerResult::unchanged());
                }
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_full_roster_does_not_delete_an_existing_member() {
        let owner = crate::profile::Identity::generate();
        let retained = crate::profile::Identity::generate();
        let newcomer = crate::profile::Identity::generate();
        let mut group = group::Group::new("kelw", &owner);
        group.add_or_update_member(group::GroupMember::from_identity(
            &retained,
            group::MemberRole::Member,
        ));
        let incoming = [
            group::GroupMember::from_identity(&owner, group::MemberRole::Owner),
            group::GroupMember::from_identity(&newcomer, group::MemberRole::Member),
        ];

        merge_group_roster(&mut group, incoming.iter(), owner.device_id());

        assert!(group.members.contains_key(retained.device_id()));
        assert!(group.members.contains_key(newcomer.device_id()));
    }

    #[test]
    fn stale_roster_cannot_resurrect_a_revoked_member() {
        let owner = crate::profile::Identity::generate();
        let member = crate::profile::Identity::generate();
        let mut group = group::Group::new("kelw", &owner);
        let mut revoked = group::GroupMember::from_identity(&member, group::MemberRole::Member);
        revoked.status = group::MemberStatus::Revoked;
        revoked.revoked_at = Some(10);
        let joined_at = revoked.joined_at;
        group.add_or_update_member(revoked);
        let mut stale = group::GroupMember::from_identity(&member, group::MemberRole::Member);
        stale.joined_at = joined_at;

        merge_group_roster(&mut group, [&stale].into_iter(), owner.device_id());

        assert_eq!(
            group.members[member.device_id()].status,
            group::MemberStatus::Revoked
        );
    }

    #[test]
    fn only_owner_roster_updates_can_change_existing_member_roles() {
        let owner = crate::profile::Identity::generate();
        let admin = crate::profile::Identity::generate();
        let member = crate::profile::Identity::generate();
        let mut group = group::Group::new("kelw", &owner);
        group.add_or_update_member(group::GroupMember::from_identity(
            &admin,
            group::MemberRole::Admin,
        ));
        group.add_or_update_member(group::GroupMember::from_identity(
            &member,
            group::MemberRole::Member,
        ));
        let mut stale = group.members[member.device_id()].clone();
        stale.role = group::MemberRole::Admin;

        merge_group_roster(&mut group, [&stale].into_iter(), admin.device_id());
        assert_eq!(
            group.members[member.device_id()].role,
            group::MemberRole::Member
        );

        merge_group_roster(&mut group, [&stale].into_iter(), owner.device_id());
        assert_eq!(
            group.members[member.device_id()].role,
            group::MemberRole::Admin
        );
    }

    #[test]
    fn a_new_invite_can_restore_a_previously_revoked_member() {
        let owner = crate::profile::Identity::generate();
        let member = crate::profile::Identity::generate();
        let mut group = group::Group::new("kelw", &owner);
        let mut revoked = group::GroupMember::from_identity(&member, group::MemberRole::Member);
        revoked.joined_at = 10;
        revoked.status = group::MemberStatus::Revoked;
        revoked.revoked_at = Some(20);
        group.add_or_update_member(revoked);
        let mut reinvite = group::GroupMember::from_identity(&member, group::MemberRole::Member);
        reinvite.joined_at = 21;
        reinvite.status = group::MemberStatus::Pending;
        reinvite.invite_id = Some("new-invite".to_owned());

        merge_group_roster(&mut group, [&reinvite].into_iter(), owner.device_id());

        let restored = &group.members[member.device_id()];
        assert_eq!(restored.status, group::MemberStatus::Pending);
        assert_eq!(restored.invite_id.as_deref(), Some("new-invite"));
    }
}
