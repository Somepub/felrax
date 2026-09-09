use super::*;

pub fn begin_key_package_request(
    identity: &Identity,
    device: NearbyDevice,
    group_id: GroupId,
    now: u64,
) -> Vec<u8> {
    let (request, created) = queue_key_package_request(identity, device, group_id, now);
    let request_id = request.request_id.clone();
    if created {
        publish_packet(discovery_packet::Body::KeyPackageRequest(request));
    }
    request_id
}

pub fn request_key_package(
    identity: &Identity,
    device: NearbyDevice,
    group_id: GroupId,
    now: u64,
) -> KeyPackageRequest {
    queue_key_package_request(identity, device, group_id, now).0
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
            !group.protocol.is_mls(),
            "group uses MLS protocol"
        );
        anyhow::ensure!(
            group
                .members
                .get(identity.device_id())
                .is_some_and(|member| member.role.can_manage_members()
                    && member.status == MemberStatus::Active),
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
        let mut request = NearbyInviteRequest {
            request_id: invite_id.clone(),
            invite_id,
            discovery_id: device.discovery_id,
            group_id,
            welcome: Vec::new(),
            group_name: group.name.clone(),
            owner_device_id: group.owner_device_id.clone(),
            members: group.members.clone(),
            sender_device_id: String::new(),
            sender_signing_public_key: [0; 32],
            target_signing_public_key: device.signing_public_key,
            expires_at: now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
            protocol: group.protocol,
            static_key_packages: package.into_iter().map(Into::into).collect(),
            signature: Vec::new(),
        };
        request.sign(&identity);
        anyhow::Ok(request)
    })?;
    start_outbound_invite(request);
    Ok(())
}

fn queue_key_package_request(
    identity: &Identity,
    device: NearbyDevice,
    group_id: GroupId,
    now: u64,
) -> (KeyPackageRequest, bool) {
    let Some(service) = active_service() else {
        return (
            new_key_package_request(identity, &device, group_id, now),
            true,
        );
    };
    service.queue_key_package_request(identity, device, group_id, now)
}

pub(super) fn new_key_package_request(
    identity: &Identity,
    device: &NearbyDevice,
    group_id: GroupId,
    now: u64,
) -> KeyPackageRequest {
    let mut request = KeyPackageRequest {
        request_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
        target_discovery_id: uuid_bytes(&device.discovery_id).unwrap_or_default(),
        group_id: group_id.to_be_bytes().to_vec(),
        expires_at: now.saturating_add(KEY_PACKAGE_REQUEST_TTL_SECONDS),
        requester_signing_public_key: identity.signing_public_key().to_vec(),
        signature: Vec::new(),
    };
    request.signature = identity.sign_bytes(&request.encode_to_vec()).to_vec();
    request
}

pub fn verify_key_package_request(request: &KeyPackageRequest, now: u64) -> bool {
    if request.request_id.len() != 16
        || request.group_id.len() != 16
        || request.target_discovery_id.len() != 16
        || request.expires_at < now
        || request.expires_at > now.saturating_add(KEY_PACKAGE_REQUEST_TTL_SECONDS * 2)
    {
        return false;
    }
    let Ok(key): Result<[u8; 32], _> = request.requester_signing_public_key.as_slice().try_into()
    else {
        return false;
    };
    let Ok(verifying) = VerifyingKey::from_bytes(&key) else {
        return false;
    };
    let Ok(signature): Result<[u8; 64], _> = request.signature.as_slice().try_into() else {
        return false;
    };
    let mut unsigned = request.clone();
    unsigned.signature.clear();
    verifying
        .verify(
            &unsigned.encode_to_vec(),
            &Signature::from_bytes(&signature),
        )
        .is_ok()
}

pub fn key_package_response(
    profile_store: &ProfileStoreHandle,
    request: &KeyPackageRequest,
    now: u64,
) -> anyhow::Result<Option<KeyPackageResponse>> {
    if !uuid_string(&request.target_discovery_id).is_some_and(|id| is_local_discovery_id(&id))
        || !verify_key_package_request(request, now)
    {
        return Ok(None);
    }

    let Some(service) = active_service() else {
        return Ok(None);
    };
    {
        let mut state = service.state.lock();
        state
            .key_package_responses
            .retain(|_, response| response.expires_at >= now);
        if let Some(response) = state.key_package_responses.get(&request.request_id) {
            return Ok(Some(response.clone()));
        }
    }

    let response = profile_store.edit(|profile| {
        let key_package = group::mls::generate_key_package(&mut profile.identity)?;
        let mut response = KeyPackageResponse {
            request_id: request.request_id.clone(),
            key_package,
            expires_at: request.expires_at,
            responder_signing_public_key: Vec::new(),
            signature: Vec::new(),
        };
        sign_key_package_response(&profile.identity, &mut response);
        anyhow::Ok(response)
    })?;
    let mut state = service.state.lock();
    Ok(Some(
        state
            .key_package_responses
            .entry(request.request_id.clone())
            .or_insert(response)
            .clone(),
    ))
}

pub fn sign_key_package_response(identity: &Identity, response: &mut KeyPackageResponse) {
    response.responder_signing_public_key = identity.signing_public_key().to_vec();
    response.signature.clear();
    response.signature = identity.sign_bytes(&response.encode_to_vec()).to_vec();
}

pub fn take_key_package_response(
    response: &KeyPackageResponse,
    now: u64,
) -> Option<PendingKeyPackageRequest> {
    active_service()?.take_key_package_response(response, now)
}

pub fn retry_key_package_requests(now: u64) -> Vec<KeyPackageRequest> {
    let Some(service) = active_service() else {
        return Vec::new();
    };
    let mut state = service.state.lock();
    let pending = &mut state.pending_key_packages;
    pending.retain(|_, request| request.request.expires_at >= now);

    let mut retries = Vec::new();
    for request in pending.values_mut() {
        if request.attempts > KEY_PACKAGE_RETRY_DELAYS_SECONDS.len() || now < request.next_retry_at
        {
            continue;
        }

        retries.push(request.request.clone());
        request.attempts += 1;
        request.next_retry_at = request.next_retry_at.saturating_add(
            KEY_PACKAGE_RETRY_DELAYS_SECONDS
                .get(request.attempts - 1)
                .copied()
                .unwrap_or(KEY_PACKAGE_REQUEST_TTL_SECONDS),
        );
    }
    retries
}
