use super::*;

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
            discovery_packet::Body::KeyPackageRequest(request) => {
                let now = now_ts().seconds.max(0) as u64;
                match self
                    .discovery
                    .key_package_response(&self.profile_store, &request, now)
                {
                    Ok(Some(response)) => {
                        log::trace!(
                            "Answering targeted MLS key-package request requester={}",
                            short_binary_id(&request.requester_signing_public_key)
                        );
                        self.discovery
                            .publish_packet(discovery_packet::Body::KeyPackageResponse(response));
                    }
                    Ok(None) => {}
                    Err(error) => {
                        log::warn!("Unable to create MLS key-package response: {error}");
                    }
                }
                Ok(ControllerResult::unchanged())
            }

            discovery_packet::Body::KeyPackageResponse(response) => {
                let now = now_ts().seconds.max(0) as u64;
                let Some(pending) = self.discovery.take_key_package_response(&response, now) else {
                    return Ok(ControllerResult::unchanged());
                };

                let result = self.profile_store.edit(|profile| {
                    let group = profile
                        .groups
                        .entries
                        .values()
                        .find(|group| group.id == pending.group_id)
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("group no longer exists"))?;
                    let local_member = group
                        .members
                        .get(profile.identity.device_id())
                        .ok_or_else(|| anyhow::anyhow!("local member metadata is missing"))?;
                    if !local_member.role.can_manage_members() {
                        anyhow::bail!("local member cannot invite group members");
                    }

                    let bundle = mls::prepare_add_member(
                        &mut profile.identity,
                        group.id,
                        &response.key_package,
                        &pending.device.device_id,
                    )?;
                    let state = mls::apply_pending_commit(&mut profile.identity, group.id)?;
                    let welcome = bundle
                        .welcomes
                        .first()
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("MLS add produced no Welcome"))?;
                    let invite_id = uuid::Uuid::new_v4().to_string();
                    let invited_member = group::GroupMember {
                        device_id: pending.device.device_id.clone(),
                        display_name: pending.device.display_name.clone(),
                        signing_public_key: pending.device.signing_public_key,
                        encryption_public_key: pending.device.encryption_public_key,
                        role: group::MemberRole::Member,
                        status: group::MemberStatus::Pending,
                        joined_at: now,
                        invite_id: Some(invite_id.clone()),
                        revoked_at: None,
                        last_seen: None,
                    };
                    let (group_name, owner_device_id, members) = {
                        let group = profile
                            .groups
                            .entries
                            .values_mut()
                            .find(|group| group.id == pending.group_id)
                            .ok_or_else(|| anyhow::anyhow!("group no longer exists"))?;
                        group.key_epoch = state.epoch;
                        group.add_or_update_member(invited_member);
                        (
                            group.name.clone(),
                            group.owner_device_id.clone(),
                            group.members.clone(),
                        )
                    };
                    let mut invite = discovery::NearbyInviteRequest {
                        request_id: invite_id.clone(),
                        invite_id,
                        discovery_id: pending.device.discovery_id,
                        group_id: group.id,
                        welcome,
                        group_name,
                        owner_device_id,
                        members,
                        sender_device_id: String::new(),
                        sender_signing_public_key: [0; 32],
                        target_signing_public_key: pending.device.signing_public_key,
                        expires_at: now.saturating_add(600),
                        protocol: group.protocol,
                        static_key_packages: Vec::new(),
                        signature: Vec::new(),
                    };
                    invite.sign(&profile.identity);
                    anyhow::Ok((bundle, invite))
                });

                match result {
                    Ok((bundle, invite)) => {
                        publish(EnvelopeBuilder::mls(
                            pending.group_id,
                            MlsMessageKind::MlsCommit,
                            bundle.epoch,
                            bundle.commit,
                        ));
                        self.discovery.start_outbound_invite(invite, now);
                        log::debug!(
                            "Started MLS invite group={} device={}",
                            display_group_id(pending.group_id),
                            pending.device.device_id
                        );
                    }
                    Err(error) => {
                        log::warn!(
                            "Unable to prepare MLS invite after key-package response: {error}"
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
                if !discovery::verify_invite_decision(&decision, now) {
                    log::warn!("Dropping invalid or expired invite decision");
                    return Ok(ControllerResult::unchanged());
                }
                let Some(group_id) = group::decode_group_id(&decision.group_id) else {
                    return Ok(ControllerResult::unchanged());
                };
                let Some(invite_id) = discovery::invite_decision_id(&decision) else {
                    return Ok(ControllerResult::unchanged());
                };
                self.discovery.complete_outbound_invite(&invite_id);
                let Some(device_id) = discovery::invite_decision_device_id(&decision) else {
                    return Ok(ControllerResult::unchanged());
                };
                let transition = self.profile_store.edit(|profile| {
                    let local_device_id = profile.identity.device_id().to_owned();
                    let Some(existing) = profile
                        .groups
                        .entries
                        .values_mut()
                        .find(|group| group.id == group_id)
                    else {
                        return None;
                    };
                    let local_is_owner = existing.owner_device_id == local_device_id;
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
                        Some((true, false))
                    } else {
                        member.status = group::MemberStatus::Revoked;
                        member.revoked_at = Some(decision.decided_at);
                        Some((true, local_is_owner))
                    }
                });

                let Some((changed, should_remove_from_mls)) = transition else {
                    return Ok(ControllerResult::unchanged());
                };
                if decision.accepted {
                    let identity = self.profile.read().identity.clone();
                    let _ = self
                        .discovery
                        .publish_group_presence(&identity, group_id, now);
                }
                if should_remove_from_mls {
                    let removal = self.profile_store.edit(|profile| {
                        let bundle = mls::prepare_remove_member(
                            &mut profile.identity,
                            group_id,
                            &device_id,
                        )?;
                        let state = mls::apply_pending_commit(&mut profile.identity, group_id)?;
                        if let Some(group) = profile
                            .groups
                            .entries
                            .values_mut()
                            .find(|group| group.id == group_id)
                        {
                            group.key_epoch = state.epoch;
                        }
                        anyhow::Ok(bundle)
                    });
                    match removal {
                        Ok(bundle) => publish(EnvelopeBuilder::mls(
                            group_id,
                            MlsMessageKind::MlsCommit,
                            bundle.epoch,
                            bundle.commit,
                        )),
                        Err(error) => log::warn!(
                            "Unable to remove declined invite from MLS group={}: {error}",
                            display_group_id(group_id)
                        ),
                    }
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
                if self.profile.read().groups.is_in_group(group_id) {
                    log::debug!(
                        "Ignoring discovery invite for a group this device already joined group={}",
                        display_group_id(group_id)
                    );
                    return Ok(ControllerResult::unchanged());
                }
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
                            invite_id: (status == group::MemberStatus::Pending)
                                .then_some(invite_id.clone()),
                            revoked_at: None,
                            last_seen: None,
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
                    protocol: match GroupProtocol::try_from(invite.protocol)
                        .unwrap_or(GroupProtocol::Mls)
                    {
                        GroupProtocol::StaticGroupKey => group::GroupProtocol::StaticGroupKey,
                        GroupProtocol::TransportOnly => group::GroupProtocol::TransportOnly,
                        _ => group::GroupProtocol::Mls,
                    },
                    static_key_packages: invite
                        .static_key_packages
                        .into_iter()
                        .map(Into::into)
                        .collect(),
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
                    "Staging discovery MLS invite group=\"{}\" id={} \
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
                let Some(device) = discovery::device_from_announcement(announcement) else {
                    return Ok(ControllerResult::unchanged());
                };
                let changed = self.profile.read().groups.entries.values().any(|group| {
                    group.members.get(&device.device_id).is_some_and(|member| {
                        member.signing_public_key == device.signing_public_key
                            && member.display_name != device.display_name
                    })
                });
                if changed {
                    self.profile_store.edit(|profile| {
                        for group in profile.groups.entries.values_mut() {
                            let Some(member) = group.members.get_mut(&device.device_id) else {
                                continue;
                            };
                            if member.signing_public_key == device.signing_public_key
                                && member.display_name != device.display_name
                            {
                                member.display_name.clone_from(&device.display_name);
                            }
                        }
                    });
                }
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
        }
    }
}
