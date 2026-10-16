use super::*;
use crate::{felrax_discovery, notifications, platform, profile};

impl MapController {
    pub(super) fn receive_discovery(
        &mut self,
        payload: &DiscoveryPayload,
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
                    let should_respond = {
                        let profile = self.profile.read();
                        let Some(existing) = profile
                            .groups
                            .entries
                            .values()
                            .find(|group| group.id == group_id)
                        else {
                            return Ok(ControllerResult::unchanged());
                        };
                        let sender_authorized = existing
                            .members
                            .get(&sender_device_id)
                            .is_some_and(|member| {
                                member.status == group::MemberStatus::Active
                                    && member.signing_public_key.as_slice()
                                        == event.sender_signing_public_key.as_slice()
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
                        sender_authorized && local_authorized && addressed_to_local
                    };
                    if should_respond
                        && self
                            .discovery
                            .allow_roster_response(group_id, &sender_device_id, now)
                        && let Err(error) = discovery::publish_group_roster_to_device(
                            &self.profile_store,
                            group_id,
                            &sender_device_id,
                            now,
                        )
                    {
                        log::warn!(
                            "Unable to publish requested group roster group={}: {error}",
                            display_group_id(group_id)
                        );
                    }
                    return Ok(ControllerResult::unchanged());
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
                if remove_local_group && let Some(context) = platform::try_get_platform_context() {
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
                            id: format!("group:event:{}:{now}", display_group_id(group_id)),
                            title: title.to_owned(),
                            body,
                        });
                }
                let local_is_roster_publisher = {
                    let profile = self.profile.read();
                    profile
                        .groups
                        .entries
                        .values()
                        .find(|group| group.id == group_id)
                        .and_then(|group| {
                            group
                                .members
                                .values()
                                .filter(|member| {
                                    member.status == group::MemberStatus::Active
                                        && member.role.can_manage_members()
                                })
                                .map(|member| member.device_id.as_str())
                                .min()
                        })
                        == Some(profile.identity.device_id())
                };
                if event_type == felrax_discovery::GroupEventType::GroupJoined
                    && local_is_roster_publisher
                    && let Err(error) =
                        discovery::publish_group_roster(&self.profile_store, group_id, now)
                {
                    log::warn!(
                        "Unable to publish roster after group member joined group={}: {error}",
                        display_group_id(group_id)
                    );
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
                let members = {
                    let profile = self.profile.read();
                    let mut members = Vec::new();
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
                            [] => log::debug!(
                                "Ignoring group presence for unknown member group=\"{}\" ({}) member={}",
                                group.name,
                                display_group_id(group_id),
                                short_binary_id(&member_id)
                            ),
                            _ => log::warn!(
                                "Ignoring group presence with ambiguous member ID group=\"{}\" ({}) member={}",
                                group.name,
                                display_group_id(group_id),
                                short_binary_id(&member_id)
                            ),
                        }
                    }
                    members
                };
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
                    let epoch: [u8; 16] = match request.roster_epoch.as_slice().try_into() {
                        Ok(epoch) if authorized_sender => epoch,
                        _ => return Ok(ControllerResult::unchanged()),
                    };
                    let revision_status = self.discovery.accept_roster_revision(
                        group_id,
                        request.sender_signing_public_key,
                        epoch,
                        request.roster_revision,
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
                        let removed_from_group = request
                            .members
                            .get(&local_device_id)
                            .is_some_and(|member| member.status == group::MemberStatus::Revoked);
                        let group_name = existing.name.clone();
                        if full_roster {
                            existing
                                .members
                                .retain(|device_id, _| request.members.contains_key(device_id));
                        }
                        let members = request.members.values().filter(|member| {
                            request.roster_sync
                                || member.invite_id.as_deref() == Some(request.invite_id.as_str())
                        });
                        for member in members {
                            existing.add_or_update_member(member.clone());
                        }
                        if request.roster_sync {
                            for device_id in &request.removed_device_ids {
                                existing.members.remove(device_id);
                            }
                        }
                        if !request.audit_log.is_empty() {
                            existing.audit_log = request.audit_log.clone();
                        }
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
                        Some((!removed_from_group, group_name, removed_from_group))
                    });
                    let Some((changed, group_name, removed_from_group)) = update else {
                        return Ok(ControllerResult::unchanged());
                    };
                    if removed_from_group {
                        if let Some(context) = platform::try_get_platform_context() {
                            context
                                .notifications
                                .publish(notifications::NotificationEvent {
                                    id: format!(
                                        "group:removed:{}:{now}",
                                        display_group_id(group_id)
                                    ),
                                    title: "Removed from group".to_owned(),
                                    body: format!("You were removed from group {group_name}"),
                                });
                        }
                        return Ok(ControllerResult {
                            map_changed: false,
                            ui_changed: true,
                        });
                    }
                    if changed {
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
