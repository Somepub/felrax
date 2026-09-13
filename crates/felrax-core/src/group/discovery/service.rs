use super::*;

#[derive(Debug, Clone, Copy)]
pub(super) struct ResolvedInvite {
    pub(super) group_id: GroupId,
    pub(super) accepted: bool,
    pub(super) expires_at: u64,
}

#[derive(Default)]
pub(super) struct LocalDiscoverySchedule {
    pub(super) discovery_id: String,
    pub(super) device_id: String,
    pub(super) display_name: String,
    pub(super) last_announcement_at: u64,
    pub(super) last_presence_at: u64,
    pub(super) response_pending: bool,
    pub(super) last_response_at: u64,
    pub(super) answered_discovery_ids: BTreeSet<String>,
    pub(super) last_group_activity: BTreeMap<GroupId, u64>,
}

#[derive(Default)]
pub(super) struct DiscoveryState {
    pub(super) nearby_devices: DiscoveryRegistry,
    pub(super) inbound_invites: BTreeMap<String, NearbyInviteRequest>,
    pub(super) local_discovery_ids: BTreeSet<String>,
    pub(super) pending_key_packages: BTreeMap<Vec<u8>, PendingKeyPackageRequest>,
    pub(super) key_package_responses: BTreeMap<Vec<u8>, KeyPackageResponse>,
    pub(super) outbound_invites: BTreeMap<String, PendingOutboundInvite>,
    pub(super) resolved_inbound_invites: BTreeMap<String, ResolvedInvite>,
    pub(super) local_schedule: LocalDiscoverySchedule,
}

pub struct DiscoveryService {
    pub(super) state: Mutex<DiscoveryState>,
    pub(super) network: Arc<NetworkBus>,
}

pub type DiscoveryServiceHandle = Arc<DiscoveryService>;

impl DiscoveryService {
    pub fn new(network: Arc<NetworkBus>) -> Self {
        Self {
            state: Mutex::new(DiscoveryState::default()),
            network,
        }
    }

    pub fn announce(&self, device: NearbyDevice) {
        self.state.lock().nearby_devices.announce(device);
    }

    pub fn visible(&self, now: u64) -> Vec<NearbyDevice> {
        self.state.lock().nearby_devices.visible(now)
    }

    pub fn remove(&self, discovery_id: &str) -> Option<NearbyDevice> {
        self.state.lock().nearby_devices.remove(discovery_id)
    }

    pub fn observe_local_group_activity(&self, group_id: GroupId, now: u64) {
        self.state
            .lock()
            .local_schedule
            .last_group_activity
            .insert(group_id, now);
    }

    pub fn observe_remote_announcement(&self, discovery_id: &str, device_id: &str) {
        let mut state = self.state.lock();
        let schedule = &mut state.local_schedule;
        if !discovery_id.is_empty()
            && discovery_id != schedule.discovery_id
            && device_id != schedule.device_id
            && schedule
                .answered_discovery_ids
                .insert(discovery_id.to_owned())
        {
            if schedule.answered_discovery_ids.len() > 1_024 {
                schedule.answered_discovery_ids.clear();
                schedule
                    .answered_discovery_ids
                    .insert(discovery_id.to_owned());
            }
            schedule.response_pending = true;
        }
    }

    pub fn register_local_discovery_id(&self, discovery_id: String) {
        self.state.lock().local_discovery_ids.insert(discovery_id);
    }

    pub fn is_local_discovery_id(&self, discovery_id: &str) -> bool {
        self.state.lock().local_discovery_ids.contains(discovery_id)
    }

    pub fn pending_inbound_invites(&self) -> Vec<NearbyInviteRequest> {
        self.state
            .lock()
            .inbound_invites
            .values()
            .cloned()
            .collect()
    }

    pub fn take_inbound_invite(&self, request_id: &str) -> Option<NearbyInviteRequest> {
        self.state.lock().inbound_invites.remove(request_id)
    }

    pub fn complete_outbound_invite(&self, invite_id: &str) {
        self.state.lock().outbound_invites.remove(invite_id);
    }

    pub fn request_key_package(
        &self,
        identity: &Identity,
        device: NearbyDevice,
        group_id: GroupId,
        now: u64,
    ) -> KeyPackageRequest {
        self.queue_key_package_request(identity, device, group_id, now)
            .0
    }

    pub(super) fn queue_key_package_request(
        &self,
        identity: &Identity,
        device: NearbyDevice,
        group_id: GroupId,
        now: u64,
    ) -> (KeyPackageRequest, bool) {
        let mut state = self.state.lock();
        let pending = &mut state.pending_key_packages;
        if let Some(existing) = pending.values().find(|request| {
            request.request.expires_at >= now
                && request.group_id == group_id
                && request.device.device_id == device.device_id
        }) {
            return (existing.request.clone(), false);
        }
        let request = super::new_key_package_request(identity, &device, group_id, now);
        pending.insert(
            request.request_id.clone(),
            PendingKeyPackageRequest {
                device,
                group_id,
                request: request.clone(),
                attempts: 1,
                next_retry_at: now.saturating_add(KEY_PACKAGE_RETRY_DELAYS_SECONDS[0]),
            },
        );
        (request, true)
    }

    pub fn take_key_package_response(
        &self,
        response: &KeyPackageResponse,
        now: u64,
    ) -> Option<PendingKeyPackageRequest> {
        let mut state = self.state.lock();
        let requests = &mut state.pending_key_packages;
        let pending = requests.get(&response.request_id)?.clone();
        if response.expires_at < now
            || pending.request.expires_at < now
            || response.expires_at > pending.request.expires_at
            || response.key_package.is_empty()
        {
            return None;
        }
        let key: [u8; 32] = response
            .responder_signing_public_key
            .as_slice()
            .try_into()
            .ok()?;
        if key != pending.device.signing_public_key {
            return None;
        }
        let verifying = VerifyingKey::from_bytes(&key).ok()?;
        let signature: [u8; 64] = response.signature.as_slice().try_into().ok()?;
        let mut unsigned = response.clone();
        unsigned.signature.clear();
        verifying
            .verify(
                &unsigned.encode_to_vec(),
                &Signature::from_bytes(&signature),
            )
            .ok()?;
        requests.remove(&response.request_id);
        Some(pending)
    }

    pub fn publish_packet(&self, body: discovery_packet::Body) -> bool {
        let kind = match &body {
            discovery_packet::Body::Announcement(_) => "announcement",
            discovery_packet::Body::Invite(_) => "invite",
            discovery_packet::Body::Presence(_) => "presence",
            discovery_packet::Body::KeyPackageRequest(_) => "key-package-request",
            discovery_packet::Body::KeyPackageResponse(_) => "key-package-response",
            discovery_packet::Body::InviteDecision(_) => "invite-decision",
        };
        let packet = DiscoveryPacket {
            version: 1,
            body: Some(body),
        };
        let packet = packet.encode_to_vec();
        let payload_size = packet.len();
        let envelope = Envelope {
            version: Version::Version1 as i32,
            transport_uid: random_message_id(),
            group_id: Vec::new(),
            body: Some(envelope::Body::Discovery(DiscoveryPayload { packet })),
        };
        log::debug!(
            "APP TX discovery={} message={} payload={}B env={}B",
            kind,
            short_binary_id(&envelope.transport_uid),
            payload_size,
            envelope.encoded_len()
        );
        !matches!(
            self.network.send_envelope(envelope),
            PublishDisposition::Failed
        )
    }

    pub fn key_package_response(
        &self,
        profile_store: &ProfileStoreHandle,
        request: &KeyPackageRequest,
        now: u64,
    ) -> anyhow::Result<Option<KeyPackageResponse>> {
        if !uuid_string(&request.target_discovery_id)
            .is_some_and(|id| self.is_local_discovery_id(&id))
            || !verify_key_package_request(request, now)
        {
            return Ok(None);
        }
        {
            let mut state = self.state.lock();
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
        let mut state = self.state.lock();
        Ok(Some(
            state
                .key_package_responses
                .entry(request.request_id.clone())
                .or_insert(response)
                .clone(),
        ))
    }

    pub fn publish_group_presence(&self, identity: &Identity, group_id: GroupId, now: u64) -> bool {
        let mut published = true;
        for presence in super::group_presence_packets(identity, [group_id], now) {
            published &= self.publish_packet(discovery_packet::Body::Presence(presence));
        }
        published
    }

    pub fn start_outbound_invite(&self, request: NearbyInviteRequest, now: u64) {
        let Some(packet) = request.to_proto() else {
            log::error!("Unable to encode outbound invite identifiers");
            return;
        };
        let mut state = self.state.lock();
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
        if !self.publish_packet(discovery_packet::Body::Invite(packet)) {
            log::warn!(
                "Unable to publish {:?} invite invite={} group={}",
                request.protocol,
                request.invite_id,
                group::display_group_id(request.group_id)
            );
        }
    }

    pub fn stage_inbound_invite(&self, request: NearbyInviteRequest, now: u64) {
        if !request.protocol.is_available() {
            log::warn!(
                "Ignoring inbound {} invite: protocol is not compiled into this Felrax build",
                request.protocol.label()
            );
            return;
        }
        if !request.verify() {
            log::warn!("Dropping nearby invite with an invalid owner signature");
            return;
        }
        let mut state = self.state.lock();
        let resolved = &mut state.resolved_inbound_invites;
        resolved.retain(|_, decision| decision.expires_at >= now);
        if resolved.contains_key(&request.invite_id) {
            return;
        }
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
    }

    pub fn resolved_invite_decision(&self, invite_id: &str, now: u64) -> Option<(GroupId, bool)> {
        let mut state = self.state.lock();
        let resolved = &mut state.resolved_inbound_invites;
        resolved.retain(|_, decision| decision.expires_at >= now);
        let decision = resolved.get(invite_id)?;
        Some((decision.group_id, decision.accepted))
    }

    pub fn publish_invite_decision(
        &self,
        identity: &Identity,
        invite_id: &str,
        group_id: GroupId,
        accepted: bool,
        now: u64,
    ) {
        self.state.lock().resolved_inbound_invites.insert(
            invite_id.to_owned(),
            ResolvedInvite {
                group_id,
                accepted,
                expires_at: now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
            },
        );
        let mut decision = InviteDecision {
            invite_id: super::uuid_bytes(invite_id).unwrap_or_default(),
            group_id: group_id.to_be_bytes().to_vec(),
            accepted,
            decided_at: now,
            expires_at: now.saturating_add(INVITE_DECISION_TTL_SECONDS),
            signing_public_key: identity.signing_public_key().to_vec(),
            signature: Vec::new(),
        };
        super::sign_invite_decision(identity, &mut decision);
        self.publish_packet(discovery_packet::Body::InviteDecision(decision));
    }

    pub fn retry_key_package_requests(&self, now: u64) -> Vec<KeyPackageRequest> {
        let mut state = self.state.lock();
        let pending = &mut state.pending_key_packages;
        pending.retain(|_, request| request.request.expires_at >= now);
        let mut retries = Vec::new();
        for request in pending.values_mut() {
            if request.attempts > KEY_PACKAGE_RETRY_DELAYS_SECONDS.len()
                || now < request.next_retry_at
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

    pub fn maintain_local(
        &self,
        identity: &Identity,
        groups: &Groups,
        location_reporting_enabled: bool,
        now: u64,
    ) {
        let (announcement, presence_groups, presence_due, response_due) = {
            let mut state = self.state.lock();
            let schedule = &mut state.local_schedule;
            let identity_changed = schedule.device_id != identity.device_id()
                || schedule.display_name != identity.callsign;
            schedule.device_id = identity.device_id().to_owned();
            schedule.display_name.clone_from(&identity.callsign);
            if schedule.discovery_id.is_empty() {
                schedule.discovery_id = uuid::Uuid::new_v4().to_string();
            }
            let announcement_due = identity_changed
                || now.saturating_sub(schedule.last_announcement_at)
                    >= ANNOUNCEMENT_INTERVAL_SECONDS;
            let presence_due =
                now.saturating_sub(schedule.last_presence_at) >= PRESENCE_REFRESH_INTERVAL_SECS;
            let response_due =
                schedule.response_pending && now.saturating_sub(schedule.last_response_at) >= 2;
            if !(announcement_due || response_due || presence_due) {
                return;
            }
            let announcement =
                (announcement_due || response_due).then(|| schedule.discovery_id.clone());
            let presence_groups = if presence_due {
                schedule.last_group_activity.retain(|_, observed_at| {
                    now.saturating_sub(*observed_at) <= PRESENCE_REFRESH_INTERVAL_SECS
                });
                groups
                    .entries
                    .values()
                    .filter_map(|group| {
                        let member = group.members.get(identity.device_id())?;
                        if member.status != MemberStatus::Active
                            || (location_reporting_enabled
                                && group.enabled
                                && group.send
                                && group.location_send)
                            || schedule.last_group_activity.get(&group.id).is_some_and(
                                |observed_at| {
                                    now.saturating_sub(*observed_at)
                                        < PRESENCE_REFRESH_INTERVAL_SECS
                                },
                            )
                        {
                            None
                        } else {
                            Some(group.id)
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            };
            (announcement, presence_groups, presence_due, response_due)
        };

        let announcement_published = if let Some(discovery_id) = announcement {
            let mut announcement = NearbyDevice {
                discovery_id,
                device_id: identity.device_id().to_owned(),
                display_name: identity.callsign.clone(),
                signing_public_key: identity.signing_public_key(),
                encryption_public_key: identity.encryption_public_key(),
                capabilities: vec!["network".to_owned(), "presence".to_owned()],
                expires_at: now + 600,
                signature: Vec::new(),
            };
            announcement.sign(identity);
            self.register_local_discovery_id(announcement.discovery_id.clone());
            if let Some(announcement) = announcement.to_proto() {
                self.publish_packet(discovery_packet::Body::Announcement(announcement))
            } else {
                log::error!("Unable to encode local discovery announcement ID");
                false
            }
        } else {
            false
        };
        let presence_published = if presence_due {
            let packets = super::group_presence_packets(identity, presence_groups, now);
            packets.into_iter().fold(true, |published, presence| {
                published && self.publish_packet(discovery_packet::Body::Presence(presence))
            })
        } else {
            false
        };
        let mut state = self.state.lock();
        let schedule = &mut state.local_schedule;
        if announcement_published {
            schedule.last_announcement_at = now;
        }
        if response_due {
            schedule.last_response_at = now;
            schedule.response_pending = false;
        }
        if presence_published {
            schedule.last_presence_at = now;
        }
    }
}

pub(super) fn active_service() -> Option<DiscoveryServiceHandle> {
    crate::platform::try_get_platform_context().map(|context| context.discovery.clone())
}
