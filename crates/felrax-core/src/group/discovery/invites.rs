use super::*;

pub fn publish_invite_decision(
    identity: &Identity,
    invite_id: &str,
    group_id: GroupId,
    accepted: bool,
    now: u64,
) {
    if let Some(service) = active_service() {
        service.state.lock().resolved_inbound_invites.insert(
            invite_id.to_owned(),
            ResolvedInvite {
                group_id,
                accepted,
                expires_at: now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
            },
        );
    }
    let mut decision = InviteDecision {
        invite_id: uuid_bytes(invite_id).unwrap_or_default(),
        group_id: group_id.to_be_bytes().to_vec(),
        accepted,
        decided_at: now,
        expires_at: now.saturating_add(INVITE_DECISION_TTL_SECONDS),
        signing_public_key: identity.signing_public_key().to_vec(),
        signature: Vec::new(),
    };
    sign_invite_decision(identity, &mut decision);
    publish_packet(discovery_packet::Body::InviteDecision(decision));
}

pub(super) fn sign_invite_decision(identity: &Identity, decision: &mut InviteDecision) {
    decision.signing_public_key = identity.signing_public_key().to_vec();
    decision.signature.clear();
    decision.signature = identity.sign_bytes(&decision.encode_to_vec()).to_vec();
}

pub fn verify_invite_decision(decision: &InviteDecision, now: u64) -> bool {
    if decision.invite_id.len() != 16
        || decision.group_id.len() != group::GROUP_ID_LEN
        || decision.decided_at > now.saturating_add(30)
        || decision.expires_at < now
        || decision.expires_at
            > decision
                .decided_at
                .saturating_add(INVITE_DECISION_TTL_SECONDS)
    {
        return false;
    }
    let Ok(key): Result<[u8; 32], _> = decision.signing_public_key.as_slice().try_into() else {
        return false;
    };
    let Ok(verifying) = VerifyingKey::from_bytes(&key) else {
        return false;
    };
    let Ok(signature): Result<[u8; 64], _> = decision.signature.as_slice().try_into() else {
        return false;
    };
    let mut unsigned = decision.clone();
    unsigned.signature.clear();
    verifying
        .verify(
            &unsigned.encode_to_vec(),
            &Signature::from_bytes(&signature),
        )
        .is_ok()
}

pub fn invite_decision_id(decision: &InviteDecision) -> Option<String> {
    uuid_string(&decision.invite_id)
}

pub fn invite_decision_device_id(decision: &InviteDecision) -> Option<String> {
    let key: [u8; 32] = decision.signing_public_key.as_slice().try_into().ok()?;
    Some(uid_for_public_key(&key))
}

pub fn complete_outbound_invite(invite_id: &str) {
    if let Some(service) = active_service() {
        service.state.lock().outbound_invites.remove(invite_id);
    }
}

pub fn outbound_invite_retry_at(invite_id: &str, now: u64) -> Option<u64> {
    let service = active_service()?;
    let mut state = service.state.lock();
    let pending = &mut state.outbound_invites;
    let invite = pending.get(invite_id)?;
    if invite.expires_at < now {
        pending.remove(invite_id);
        return None;
    }
    Some(invite.manual_retry_at)
}

pub fn retry_outbound_invite(invite_id: &str, now: u64) -> OutboundInviteRetry {
    let (packet, retry_at) = {
        let Some(service) = active_service() else {
            return OutboundInviteRetry::Missing;
        };
        let mut state = service.state.lock();
        let pending = &mut state.outbound_invites;
        let Some(invite) = pending.get_mut(invite_id) else {
            return OutboundInviteRetry::Missing;
        };
        if invite.expires_at < now || invite.request.expires_at < now {
            pending.remove(invite_id);
            return OutboundInviteRetry::Expired;
        }
        if invite.manual_retry_at > now {
            return OutboundInviteRetry::Waiting {
                retry_at: invite.manual_retry_at,
            };
        }
        let Some(packet) = invite.request.to_proto() else {
            return OutboundInviteRetry::Missing;
        };
        invite.manual_retry_at = now.saturating_add(OUTBOUND_INVITE_MANUAL_RETRY_AFTER_SECONDS);
        (packet, invite.manual_retry_at)
    };

    if publish_packet(discovery_packet::Body::Invite(packet)) {
        log::info!(
            "Resent MLS invite invite={} retry_after={}s",
            short_binary_id(invite_id.as_bytes()),
            retry_at.saturating_sub(now)
        );
        OutboundInviteRetry::Sent
    } else {
        OutboundInviteRetry::Waiting { retry_at }
    }
}

pub fn invite_workflow_pending(discovery_id: &str, group_id: GroupId) -> bool {
    let Some(service) = active_service() else {
        return false;
    };
    let now = time::now_ts().seconds.max(0) as u64;
    let state = service.state.lock();
    let awaiting_key_package = state.pending_key_packages.values().any(|request| {
        request.request.expires_at >= now
            && request.group_id == group_id
            && request.device.discovery_id == discovery_id
    });
    awaiting_key_package
        || state.outbound_invites.values().any(|invite| {
            invite.manual_retry_at > now
                && invite.request.group_id == group_id
                && invite.request.discovery_id == discovery_id
        })
}

#[derive(Default)]
pub struct InviteWorkflowSnapshot {
    pending_discovery_ids: std::collections::HashSet<String>,
    retry_at: std::collections::HashMap<String, u64>,
}

impl InviteWorkflowSnapshot {
    pub fn is_pending(&self, discovery_id: &str) -> bool {
        self.pending_discovery_ids.contains(discovery_id)
    }

    pub fn retry_at(&self, invite_id: &str) -> Option<u64> {
        self.retry_at.get(invite_id).copied()
    }
}

pub fn invite_workflow_snapshot(group_id: GroupId, now: u64) -> InviteWorkflowSnapshot {
    let Some(service) = active_service() else {
        return InviteWorkflowSnapshot::default();
    };
    let state = service.state.lock();
    let mut pending_discovery_ids = std::collections::HashSet::new();
    for request in state.pending_key_packages.values() {
        if request.request.expires_at >= now && request.group_id == group_id {
            pending_discovery_ids.insert(request.device.discovery_id.clone());
        }
    }
    let mut retry_at = std::collections::HashMap::new();
    for (invite_id, invite) in &state.outbound_invites {
        if invite.manual_retry_at > now && invite.request.group_id == group_id {
            pending_discovery_ids.insert(invite.request.discovery_id.clone());
        }
        if invite.expires_at >= now {
            retry_at.insert(invite_id.clone(), invite.manual_retry_at);
        }
    }
    InviteWorkflowSnapshot {
        pending_discovery_ids,
        retry_at,
    }
}

pub fn register_local_discovery_id(discovery_id: String) {
    if let Some(service) = active_service() {
        service.register_local_discovery_id(discovery_id);
    }
}

pub fn is_local_discovery_id(discovery_id: &str) -> bool {
    active_service().is_some_and(|service| service.is_local_discovery_id(discovery_id))
}

pub fn announce(device: NearbyDevice) {
    if let Some(service) = active_service() {
        service.announce(device);
    }
}

pub fn visible(now: u64) -> Vec<NearbyDevice> {
    active_service().map_or_else(Vec::new, |service| service.visible(now))
}

pub fn remove(discovery_id: &str) -> Option<NearbyDevice> {
    active_service()?.remove(discovery_id)
}

pub fn start_outbound_invite(request: NearbyInviteRequest) {
    let now = time::now_ts().seconds.max(0) as u64;
    let Some(packet) = request.to_proto() else {
        log::error!("Unable to encode outbound invite identifiers");
        return;
    };
    let Some(service) = active_service() else {
        log::warn!("Unable to start outbound invite before platform initialization");
        return;
    };
    let mut state = service.state.lock();
    let pending = &mut state.outbound_invites;
    pending.retain(|_, invite| {
        invite.expires_at >= now
            && (invite.request.group_id != request.group_id
                || invite.request.discovery_id != request.discovery_id)
    });
    pending.insert(
        request.invite_id.clone(),
        PendingOutboundInvite {
            request: request.clone(),
            expires_at: now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
            manual_retry_at: now.saturating_add(OUTBOUND_INVITE_MANUAL_RETRY_AFTER_SECONDS),
        },
    );
    drop(state);
    if !publish_packet(discovery_packet::Body::Invite(packet)) {
        log::warn!(
            "Unable to publish {:?} invite invite={} group={}",
            request.protocol,
            request.invite_id,
            group::display_group_id(request.group_id)
        );
    }
}

pub fn stage_inbound_invite(request: NearbyInviteRequest) {
    if !request.protocol.is_available() {
        log::warn!(
            "Ignoring inbound {} invite: protocol is not compiled into this Felrax build",
            request.protocol.label()
        );
        return;
    }
    if request.verify() {
        let now = time::now_ts().seconds.max(0) as u64;
        let Some(service) = active_service() else {
            return;
        };
        let mut state = service.state.lock();
        let resolved = &mut state.resolved_inbound_invites;
        resolved.retain(|_, decision| decision.expires_at >= now);
        if resolved.contains_key(&request.invite_id) {
            return;
        }
        log::trace!(
            "Staging inbound {} invite group={} name=\"{}\" sender={}",
            request.protocol.label(),
            group::display_group_id(request.group_id),
            request.group_name,
            request.sender_device_id
        );

        if let Some(existing) = state
            .inbound_invites
            .values_mut()
            .find(|existing| existing.invite_id == request.invite_id)
        {
            *existing = request;
        } else {
            state
                .inbound_invites
                .insert(request.request_id.clone(), request);
        }
    } else {
        log::warn!("Dropping nearby invite with an invalid owner signature");
    }
}

pub fn resolved_invite_decision(invite_id: &str, now: u64) -> Option<(GroupId, bool)> {
    let service = active_service()?;
    let mut state = service.state.lock();
    let resolved = &mut state.resolved_inbound_invites;
    resolved.retain(|_, decision| decision.expires_at >= now);
    let decision = resolved.get(invite_id)?;
    Some((decision.group_id, decision.accepted))
}

pub fn pending_inbound_invites() -> Vec<NearbyInviteRequest> {
    active_service().map_or_else(Vec::new, |service| service.pending_inbound_invites())
}

pub fn take_inbound_invite(request_id: &str) -> Option<NearbyInviteRequest> {
    active_service()?.take_inbound_invite(request_id)
}

pub fn accept_inbound_invite(
    profile_store: &ProfileStoreHandle,
    request_id: &str,
) -> anyhow::Result<u128> {
    let request = take_inbound_invite(request_id)
        .ok_or_else(|| anyhow::anyhow!("inbound invite not found: {request_id}"))?;

    match accept_invite(profile_store, &request) {
        Ok(group_id) => Ok(group_id),
        Err(error) => {
            if let Some(service) = active_service() {
                service
                    .state
                    .lock()
                    .inbound_invites
                    .insert(request.request_id.clone(), request);
            }
            Err(error)
        }
    }
}

pub fn accept_invite(
    profile_store: &ProfileStoreHandle,
    request: &NearbyInviteRequest,
) -> anyhow::Result<u128> {
    anyhow::ensure!(request.verify(), "nearby invite owner signature is invalid");
    anyhow::ensure!(
        request.protocol.is_available(),
        "invited group protocol is not compiled in"
    );

    let group_id = request.group_id;

    log::trace!(
        "Accepting inbound {:?} invite group={} name=\"{}\" request={}",
        request.protocol,
        group::display_group_id(group_id),
        request.group_name,
        request.request_id
    );

    let result = profile_store.edit(|profile| -> anyhow::Result<(u64, Identity)> {
        let state = if request.protocol.is_mls() {
            let state = group::mls::join_group(&mut profile.identity, &request.welcome)?;
            anyhow::ensure!(state.group_id == group_id, "MLS Welcome group ID mismatch");
            state.epoch
        } else {
            1
        };
        let identity = profile.identity.clone();
        let local_group_id = profile.groups.add_with_id_and_protocol(
            group_id,
            request.group_name.clone(),
            &identity,
            request.protocol,
        );

        let joined = profile
            .groups
            .entries
            .values_mut()
            .find(|group| group.id == local_group_id)
            .ok_or_else(|| anyhow::anyhow!("joined group was not created"))?;

        joined.key_epoch = state;
        if request.protocol.requires_group_key() {
            let package = request
                .static_key_packages
                .iter()
                .map(|p| p.clone().into())
                .find(|package: &StaticGroupKeyPackage| {
                    package.recipient_device_id == identity.device_id().as_bytes()
                })
                .ok_or_else(|| anyhow::anyhow!("static group key package is missing"))?;
            anyhow::ensure!(
                SharedGroupKey::verify_key_package_signature(
                    group_id,
                    &package,
                    &request.sender_signing_public_key
                ),
                "invalid static group key package"
            );
            joined.static_group_key =
                Some(SharedGroupKey::unwrap_from(&identity, group_id, &package)?);
        }
        joined.owner_device_id = request.owner_device_id.clone();

        joined.enabled = true;
        joined.send = true;
        joined.receive = true;

        joined.members.clear();

        for member in request.members.values() {
            joined.add_or_update_member(member.clone());
        }
        joined.activate_identity_member(&identity, MemberRole::Member);

        Ok((state, identity))
    });

    match result {
        Ok((epoch, identity)) => {
            log::trace!(
                "Accepted inbound MLS invite group={} epoch={}",
                group::display_group_id(group_id),
                epoch
            );
            publish_invite_decision(
                &identity,
                &request.invite_id,
                group_id,
                true,
                time::now_ts().seconds.max(0) as u64,
            );
            publish_group_presence(&identity, group_id, time::now_ts().seconds.max(0) as u64);

            Ok(group_id)
        }

        Err(error) => {
            log::warn!(
                "Failed to accept inbound MLS invite group={}: {}",
                group::display_group_id(group_id),
                error
            );

            Err(error)
        }
    }
}
