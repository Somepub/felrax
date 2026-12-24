//! Invites and roster snapshots or deltas.

use super::{
    BTreeSet, ControllerResult, GroupMemberRole, GroupMemberStatus, GroupProtocol, MapController,
    MapError, discovery, display_group_id, group, merge_group_roster, notifications, now_ts,
    platform, profile, uid_for_public_key,
};
use crate::felrax_discovery::{GroupEvent, GroupInvite};
use std::collections::BTreeMap;

impl MapController {
    pub(super) fn receive_invite(
        &mut self,
        invite: GroupInvite,
    ) -> Result<ControllerResult, MapError> {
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
        let mut members = BTreeMap::<String, group::GroupMember>::new();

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

            let encryption_public_key: [u8; 32] = match member.encryption_public_key.try_into() {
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
                            && member.signing_public_key == request.sender_signing_public_key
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
                    && let Err(error) = GroupEvent::roster_request(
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
                        .filter(|member| added_member_ids.contains(member.device_id.as_str()))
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
                let existing = profile
                    .groups
                    .entries
                    .values_mut()
                    .find(|group| group.id == group_id)?;
                let sender_authorized = existing
                    .members
                    .get(&request.sender_device_id)
                    .is_some_and(|member| {
                        member.status == group::MemberStatus::Active
                            && member.role.can_manage_members()
                            && member.signing_public_key == request.sender_signing_public_key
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
                let added_members = merge_group_roster(
                    existing,
                    members,
                    &request.sender_device_id,
                    roster_revision.map(|_| local_device_id.as_str()),
                );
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
            let Some((changed, group_name, removed_from_group, added_members, added_member_names)) =
                update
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
                            id: format!("group:members:{}:{added_at}", display_group_id(group_id),),
                            kind: notifications::NotificationKind::GroupChange,
                            title: "Group membership changed".to_owned(),
                            body: if added_member_names.is_empty() {
                                format!("New members joined {group_name}")
                            } else if added_members == 1 {
                                format!("{} was added to {group_name}", added_member_names[0])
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
                        &request.sender_signing_public_key,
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
            let sender_authorized =
                existing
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
            for member in request
                .members
                .values()
                .filter(|member| member.invite_id.as_deref() == Some(request.invite_id.as_str()))
            {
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
        let inviter = request.sender_signing_public_key;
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
                &inviter,
                now_ts().seconds.max(0) as u64,
            );
        }
        Ok(ControllerResult {
            map_changed: false,
            ui_changed: true,
        })
    }
}
