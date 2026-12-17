//! Signed join, leave, removal, deletion and roster-request events.

use super::{
    ControllerResult, MapController, MapError, discovery, display_group_id, group, notifications,
    now_ts, platform, profile,
};
use crate::felrax_discovery::{GroupEvent, GroupEventType};

impl MapController {
    pub(super) fn receive_group_event(
        &mut self,
        event: GroupEvent,
    ) -> Result<ControllerResult, MapError> {
        let now = now_ts().seconds.max(0) as u64;
        let Some((group_id, sender_device_id)) = event.verify(now) else {
            log::warn!("Dropping invalid or expired group event");
            return Ok(ControllerResult::unchanged());
        };
        let Ok(event_type) = GroupEventType::try_from(event.event_type) else {
            return Ok(ControllerResult::unchanged());
        };
        if event_type == GroupEventType::GroupJoined
            && let Some(invite_id) = discovery::uuid_string(&event.invite_id)
        {
            self.discovery.complete_outbound_invite(&invite_id);
        }
        if event_type == GroupEventType::GroupRosterRequest {
            let local_device_id = self.profile.read().identity.device_id().to_owned();
            let local_signing_public_key = self.profile.read().identity.signing_public_key();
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
                        let requester_is_known = requester.is_some_and(|(status, has_invite)| {
                            status == group::MemberStatus::Active
                                || (status == group::MemberStatus::Pending && has_invite)
                        });
                        let local_authorized =
                            existing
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
            let (requester_is_group_member, requester_was_promoted) = match requester_status {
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
            let existing = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)?;
            let sender = existing.members.get(&sender_device_id)?;
            if sender.signing_public_key.as_slice() != event.sender_signing_public_key.as_slice() {
                return None;
            }
            match event_type {
                GroupEventType::GroupJoined => {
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
                GroupEventType::GroupMemberLeft => {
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
                GroupEventType::GroupMemberRemoved => {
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
                GroupEventType::GroupDeleted => {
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
                GroupEventType::GroupRosterRequest => None,
                GroupEventType::GroupEventUnspecified => None,
            }
        });
        let Some((remove_local_group, group_deleted, group_name)) = changed else {
            return Ok(ControllerResult::unchanged());
        };
        let target_device_id = <[u8; 32]>::try_from(event.target_signing_public_key.as_slice())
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
                GroupEventType::GroupJoined
                    | GroupEventType::GroupMemberLeft
                    | GroupEventType::GroupMemberRemoved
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
                GroupEventType::GroupJoined => (
                    "Group membership changed".to_owned(),
                    format!("{sender_callsign} joined {group_name}"),
                ),
                GroupEventType::GroupMemberLeft => (
                    "Group membership changed".to_owned(),
                    format!("{sender_callsign} left {group_name}"),
                ),
                GroupEventType::GroupMemberRemoved => (
                    "Group membership changed".to_owned(),
                    format!("{target_callsign} was removed from {group_name} by {sender_callsign}"),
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
                    member.status == group::MemberStatus::Active && member.role.can_manage_members()
                })
        };
        if event_type == GroupEventType::GroupJoined && local_is_manager {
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
            if let Err(error) = discovery::publish_group_roster(&self.profile_store, group_id, now)
            {
                log::warn!(
                    "Unable to publish roster after group member joined group={}: {error}",
                    display_group_id(group_id)
                );
            }
        }
        if event_type == GroupEventType::GroupJoined {
            self.publish_camera_offer_to_member(group_id, &sender_device_id);
        }
        Ok(ControllerResult {
            map_changed: false,
            ui_changed: true,
        })
    }
}
