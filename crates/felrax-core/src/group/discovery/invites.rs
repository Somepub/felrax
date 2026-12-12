//! Invites handling for group discovery.

use super::presence::publish_packet;
use super::{
    BTreeMap, BTreeSet, GroupId, GroupMember, INVITE_DECISION_TTL_SECONDS, Identity,
    InviteDecision, MemberRole, MemberStatus, NearbyDevice, NearbyInviteRequest,
    OUTBOUND_INVITE_MANUAL_RETRY_AFTER_SECONDS, OUTBOUND_INVITE_TTL_SECONDS, OutboundInviteRetry,
    PendingOutboundInvite, ProfileStoreHandle, ResolvedInvite, SealedDiscovery, SharedGroupKey,
    Signature, StaticGroupKeyPackage, VerifyingKey, active_service, discovery_packet, group,
    short_binary_id, time, uid_for_public_key, uuid_bytes, uuid_string,
};
use crate::felrax_discovery;
use ed25519_dalek::Verifier as _;
use prost::Message as _;

pub fn publish_invite_decision(
    identity: &Identity,
    invite_id: &str,
    group_id: GroupId,
    accepted: bool,
    inviter_signing_public_key: &[u8; 32],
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
    decision.sign(identity);
    match SealedDiscovery::for_device(
        discovery_packet::Body::InviteDecision(decision),
        inviter_signing_public_key,
    ) {
        Some(body) => {
            publish_packet(body);
        }
        None => log::warn!("Unable to seal an invite decision for its inviter"),
    }
}

impl InviteDecision {
    pub fn sign(&mut self, identity: &Identity) {
        self.signing_public_key = identity.signing_public_key().to_vec();
        self.signature.clear();
        self.signature = identity.sign_bytes(&self.encode_to_vec()).to_vec();
    }

    pub fn verify(&self, now: u64) -> bool {
        if self.invite_id.len() != 16
            || self.group_id.len() != group::GROUP_ID_LEN
            || self.decided_at > now.saturating_add(30)
            || self.expires_at < now
            || self.expires_at > self.decided_at.saturating_add(INVITE_DECISION_TTL_SECONDS)
        {
            return false;
        }
        let Ok(key): Result<[u8; 32], _> = self.signing_public_key.as_slice().try_into() else {
            return false;
        };
        let Ok(verifying) = VerifyingKey::from_bytes(&key) else {
            return false;
        };
        let Ok(signature): Result<[u8; 64], _> = self.signature.as_slice().try_into() else {
            return false;
        };
        let mut unsigned = self.clone();
        unsigned.signature.clear();
        verifying
            .verify(
                &unsigned.encode_to_vec(),
                &Signature::from_bytes(&signature),
            )
            .is_ok()
    }

    pub fn invite_id(&self) -> Option<String> {
        uuid_string(&self.invite_id)
    }

    pub fn sender_device_id(&self) -> Option<String> {
        let key: [u8; 32] = self.signing_public_key.as_slice().try_into().ok()?;
        Some(uid_for_public_key(&key))
    }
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
    let packet = {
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
        packet
    };

    if publish_packet(discovery_packet::Body::Invite(packet)) {
        let retry_at = now.saturating_add(OUTBOUND_INVITE_MANUAL_RETRY_AFTER_SECONDS);
        if let Some(service) = active_service()
            && let Some(invite) = service.state.lock().outbound_invites.get_mut(invite_id)
        {
            invite.manual_retry_at = retry_at;
        }
        log::info!(
            "Resent invite invite={} retry_after={}s",
            short_binary_id(invite_id.as_bytes()),
            retry_at.saturating_sub(now)
        );
        OutboundInviteRetry::Sent
    } else {
        OutboundInviteRetry::Failed
    }
}

pub fn invite_workflow_pending(discovery_id: &str, group_id: GroupId) -> bool {
    let Some(service) = active_service() else {
        return false;
    };
    let now = time::now_ts().seconds.max(0) as u64;
    let state = service.state.lock();
    state.outbound_invites.values().any(|invite| {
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

pub fn begin_static_invite(
    profile_store: &ProfileStoreHandle,
    device: NearbyDevice,
    group_id: GroupId,
    now: u64,
) -> anyhow::Result<()> {
    let request = profile_store.edit(|profile| {
        let identity = profile.identity.clone();
        let group = profile
            .groups
            .entries
            .values_mut()
            .find(|group| group.id == group_id)
            .ok_or_else(|| anyhow::anyhow!("group not found"))?;
        anyhow::ensure!(
            group
                .members
                .get(identity.device_id())
                .is_some_and(|member| {
                    member.role.can_manage_members() && member.status == MemberStatus::Active
                }),
            "not authorized to invite"
        );
        let invite_id = uuid::Uuid::new_v4().to_string();
        let member = GroupMember {
            device_id: device.device_id.clone(),
            display_name: device.display_name.clone(),
            signing_public_key: device.signing_public_key,
            encryption_public_key: device.encryption_public_key,
            role: MemberRole::Member,
            status: MemberStatus::Pending,
            joined_at: now,
            invite_id: Some(invite_id.clone()),
            revoked_at: None,
            last_seen: None,
            live_until: None,
        };
        let package = if group.protocol.requires_group_key() {
            let key = group
                .shared_key()
                .ok_or_else(|| anyhow::anyhow!("static key missing"))?;
            Some(key.wrap_for(
                &identity,
                group_id,
                device.device_id.as_bytes().to_vec(),
                &device.encryption_public_key,
            )?)
        } else {
            None
        };
        group.add_or_update_member(member);
        group.record_member_invited(identity.device_id(), &device.device_id);
        let members = [
            group.owner_device_id.as_str(),
            identity.device_id(),
            device.device_id.as_str(),
        ]
        .into_iter()
        .filter_map(|device_id| {
            group
                .members
                .get(device_id)
                .cloned()
                .map(|member| (device_id.to_owned(), member))
        })
        .collect();
        let mut request = NearbyInviteRequest {
            request_id: invite_id.clone(),
            invite_id,
            discovery_id: device.discovery_id,
            group_id,
            welcome: Vec::new(),
            group_name: group.name.clone(),
            owner_device_id: group.owner_device_id.clone(),
            members,
            sender_device_id: String::new(),
            sender_signing_public_key: [0; 32],
            target_signing_public_key: device.signing_public_key,
            expires_at: now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
            protocol: group.protocol,
            static_key_packages: package.into_iter().map(Into::into).collect(),
            roster_sync: false,
            audit_log: Vec::new(),
            full_roster: false,
            removed_device_ids: Vec::new(),
            roster_epoch: Vec::new(),
            roster_revision: 0,
            signature: Vec::new(),
        };
        request.sign(&identity);
        anyhow::Ok(request)
    })?;
    start_outbound_invite(request);
    if let Err(error) = publish_group_roster(profile_store, group_id, now) {
        log::warn!(
            "Unable to publish group roster after inviting a member group={}: {error}",
            group::display_group_id(group_id)
        );
    }
    Ok(())
}

pub fn publish_group_roster(
    profile_store: &ProfileStoreHandle,
    group_id: GroupId,
    now: u64,
) -> anyhow::Result<()> {
    publish_group_roster_to_targets(
        profile_store,
        group_id,
        now,
        |member| member.status == MemberStatus::Active,
        None,
    )
}

pub(crate) fn publish_group_roster_to_device(
    profile_store: &ProfileStoreHandle,
    group_id: GroupId,
    target_device_id: &str,
    now: u64,
) -> anyhow::Result<()> {
    publish_group_roster_to_targets(
        profile_store,
        group_id,
        now,
        |member| member.device_id == target_device_id && member.status == MemberStatus::Active,
        Some(target_device_id),
    )
}

fn publish_group_roster_to_targets(
    profile_store: &ProfileStoreHandle,
    group_id: GroupId,
    now: u64,
    include_target: impl Fn(&GroupMember) -> bool,
    force_full_target: Option<&str>,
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

    let targets = group
        .members
        .values()
        .filter(|member| include_target(member) && member.device_id != identity.device_id())
        .cloned()
        .collect::<Vec<_>>();
    let snapshot = group.members.clone();
    let group_name = group.name.clone();
    let owner_device_id = group.owner_device_id.clone();
    let protocol = group.protocol;
    drop(profile);
    let Some(service) = active_service() else {
        anyhow::bail!("discovery service is unavailable")
    };
    let revision = service.next_roster_revision(group_id, &snapshot);

    for target in targets {
        let target_device_id = target.device_id.clone();
        let target_signing_public_key = target.signing_public_key;
        let invite_id = uuid::Uuid::new_v4().to_string();
        let previous = service.published_roster(group_id, &target_device_id);
        let force_full = force_full_target == Some(target_device_id.as_str());
        if !force_full
            && previous
                .as_ref()
                .is_some_and(|previous| previous.revision == revision)
        {
            continue;
        }
        let full_roster = force_full
            || previous
                .as_ref()
                .is_none_or(|previous| previous.revision.saturating_add(1) != revision);
        let members = if full_roster {
            snapshot.clone()
        } else {
            let previous = previous.as_ref().expect("delta has previous roster");
            let mandatory = [
                identity.device_id().to_owned(),
                owner_device_id.clone(),
                target_device_id.clone(),
            ]
            .into_iter()
            .collect::<BTreeSet<_>>();
            snapshot
                .iter()
                .filter(|(device_id, member)| {
                    mandatory.contains(*device_id)
                        || previous.members.get(*device_id) != Some(*member)
                })
                .map(|(device_id, member)| (device_id.clone(), member.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        let removed_device_ids = if full_roster {
            Vec::new()
        } else {
            previous
                .as_ref()
                .into_iter()
                .flat_map(|previous| previous.members.keys())
                .filter(|device_id| !snapshot.contains_key(*device_id))
                .cloned()
                .collect()
        };
        let mut request = NearbyInviteRequest {
            request_id: invite_id.clone(),
            invite_id,
            discovery_id: String::new(),
            group_id,
            welcome: Vec::new(),
            group_name: group_name.clone(),
            owner_device_id: owner_device_id.clone(),
            members,
            sender_device_id: String::new(),
            sender_signing_public_key: [0; 32],
            target_signing_public_key,
            expires_at: now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
            protocol,
            static_key_packages: Vec::new(),
            roster_sync: true,
            audit_log: Vec::new(),
            full_roster,
            removed_device_ids,
            roster_epoch: service.roster_epoch.to_vec(),
            roster_revision: revision,
            signature: Vec::new(),
        };
        request.sign(&identity);
        let Some(packet) = request.to_proto() else {
            anyhow::bail!("unable to encode group roster")
        };
        if !service.publish_packet(discovery_packet::Body::Invite(packet)) {
            log::warn!(
                "Unable to publish group roster target={} group={}",
                short_binary_id(&target_signing_public_key),
                group::display_group_id(group_id)
            );
        } else {
            service.record_published_roster(group_id, target_device_id, revision, snapshot.clone());
        }
    }
    Ok(())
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

pub fn pending_inbound_invite_count() -> Option<usize> {
    active_service()?.pending_inbound_invite_count()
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
        let state = 1;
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
        joined.audit_log = request.audit_log.clone();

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
                "Accepted inbound group invite group={} epoch={}",
                group::display_group_id(group_id),
                epoch
            );
            if let Err(error) = felrax_discovery::GroupEvent::member_joined(
                profile_store,
                group_id,
                &request.invite_id,
            ) {
                log::warn!("Unable to publish group joined event: {error}");
            }
            if let Err(error) = felrax_discovery::GroupEvent::roster_request(
                profile_store,
                group_id,
                &request.sender_device_id,
            ) {
                log::warn!("Unable to request group roster after joining: {error}");
            }
            if let Some(service) = active_service() {
                let profile = profile_store.profile();
                let profile = profile.read();
                if let Some(group) = profile
                    .groups
                    .entries
                    .values()
                    .find(|group| group.id == group_id)
                {
                    service.publish_group_presence(
                        &identity,
                        group,
                        time::now_ts().seconds.max(0) as u64,
                    );
                }
            }

            Ok(group_id)
        }

        Err(error) => {
            log::warn!(
                "Failed to accept inbound group invite group={}: {}",
                group::display_group_id(group_id),
                error
            );

            Err(error)
        }
    }
}
