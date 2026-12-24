//! Service handling for group discovery.

use super::{
    ANNOUNCEMENT_INTERVAL_SECONDS, Arc, BTreeMap, BTreeSet, DiscoveryPacket, DiscoveryPayload,
    DiscoveryRegistry, Envelope, Group, GroupId, GroupMember, Groups, INVITE_DECISION_TTL_SECONDS,
    Identity, InviteDecision, MemberStatus, Mutex, NearbyDevice, NearbyInviteRequest, NetworkBus,
    OUTBOUND_INVITE_MANUAL_RETRY_AFTER_SECONDS, OUTBOUND_INVITE_TTL_SECONDS,
    PRESENCE_REFRESH_INTERVAL_SECS, PendingOutboundInvite, PublishDisposition, SealedDiscovery,
    Version, discovery_packet, envelope, group, random_message_id, short_binary_id,
};
use crate::platform;
use prost::Message as _;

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
    pub(super) outbound_invites: BTreeMap<String, PendingOutboundInvite>,
    pub(super) resolved_inbound_invites: BTreeMap<String, ResolvedInvite>,
    pub(super) local_schedule: LocalDiscoverySchedule,
    pub(super) latest_rosters: BTreeMap<GroupId, BTreeMap<String, GroupMember>>,
    pub(super) roster_revisions: BTreeMap<GroupId, u64>,
    pub(super) published_rosters: BTreeMap<(GroupId, String), PublishedRoster>,
    pub(super) received_roster_revisions: BTreeMap<(GroupId, [u8; 32], [u8; 16]), u64>,
    pub(super) last_roster_requests: BTreeMap<GroupId, u64>,
    pub(super) last_roster_responses: BTreeMap<(GroupId, String), u64>,
}

#[derive(Clone)]
pub(super) struct PublishedRoster {
    pub(super) revision: u64,
    pub(super) members: BTreeMap<String, GroupMember>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RosterRevisionStatus {
    Accept,
    Duplicate,
    Gap,
}

pub struct DiscoveryService {
    pub(super) state: Mutex<DiscoveryState>,
    pub(super) network: Arc<NetworkBus>,
    pub(super) roster_epoch: [u8; 16],
}

pub type DiscoveryServiceHandle = Arc<DiscoveryService>;

impl DiscoveryService {
    pub fn new(network: Arc<NetworkBus>) -> Self {
        Self {
            state: Mutex::new(DiscoveryState::default()),
            network,
            roster_epoch: *uuid::Uuid::new_v4().as_bytes(),
        }
    }

    pub(crate) fn request_server_history_reset(&self) {
        self.network.request_server_history_reset();
    }

    pub(super) fn next_roster_revision(
        &self,
        group_id: GroupId,
        members: &BTreeMap<String, GroupMember>,
    ) -> u64 {
        let mut state = self.state.lock();
        if state.latest_rosters.get(&group_id) != Some(members) {
            let revision = state
                .roster_revisions
                .get(&group_id)
                .copied()
                .unwrap_or_default()
                .saturating_add(1)
                .max(1);
            state.roster_revisions.insert(group_id, revision);
            state.latest_rosters.insert(group_id, members.clone());
        }
        state.roster_revisions.get(&group_id).copied().unwrap_or(1)
    }

    pub(super) fn published_roster(
        &self,
        group_id: GroupId,
        target_device_id: &str,
    ) -> Option<PublishedRoster> {
        self.state
            .lock()
            .published_rosters
            .get(&(group_id, target_device_id.to_owned()))
            .cloned()
    }

    pub(super) fn record_published_roster(
        &self,
        group_id: GroupId,
        target_device_id: String,
        revision: u64,
        members: BTreeMap<String, GroupMember>,
    ) {
        self.state.lock().published_rosters.insert(
            (group_id, target_device_id),
            PublishedRoster { revision, members },
        );
    }

    pub(crate) fn check_roster_revision(
        &self,
        group_id: GroupId,
        sender_key: [u8; 32],
        epoch: [u8; 16],
        revision: u64,
        full_roster: bool,
    ) -> RosterRevisionStatus {
        let state = self.state.lock();
        let key = (group_id, sender_key, epoch);
        let previous = state.received_roster_revisions.get(&key).copied();
        if full_roster {
            // A full snapshot establishes the baseline. A delta below is useful
            // only when it follows the last accepted revision without a gap.
            if previous.is_some_and(|previous| revision < previous) {
                return RosterRevisionStatus::Duplicate;
            }
            return RosterRevisionStatus::Accept;
        }
        if previous.is_some_and(|previous| revision <= previous) {
            return RosterRevisionStatus::Duplicate;
        }
        if previous.is_some_and(|previous| previous.saturating_add(1) == revision) {
            return RosterRevisionStatus::Accept;
        }
        RosterRevisionStatus::Gap
    }

    pub(crate) fn record_roster_revision(
        &self,
        group_id: GroupId,
        sender_key: [u8; 32],
        epoch: [u8; 16],
        revision: u64,
        full_roster: bool,
    ) {
        let mut state = self.state.lock();
        let key = (group_id, sender_key, epoch);
        let previous = state.received_roster_revisions.get(&key).copied();
        if previous.is_none_or(|previous| revision > previous) {
            state.received_roster_revisions.insert(key, revision);
        }
        if full_roster {
            state.last_roster_requests.remove(&group_id);
        }
    }

    pub(crate) fn allow_roster_request(&self, group_id: GroupId, now: u64) -> bool {
        const ROSTER_REQUEST_RETRY_SECONDS: u64 = 60;
        let mut state = self.state.lock();
        let allowed = state
            .last_roster_requests
            .get(&group_id)
            .is_none_or(|last| now.saturating_sub(*last) >= ROSTER_REQUEST_RETRY_SECONDS);
        if allowed {
            state.last_roster_requests.insert(group_id, now);
        }
        allowed
    }

    pub(crate) fn allow_roster_response(
        &self,
        group_id: GroupId,
        requester_device_id: &str,
        now: u64,
    ) -> bool {
        const ROSTER_RESPONSE_RETRY_SECONDS: u64 = 30;
        let mut state = self.state.lock();
        let key = (group_id, requester_device_id.to_owned());
        let allowed = state
            .last_roster_responses
            .get(&key)
            .is_none_or(|last| now.saturating_sub(*last) >= ROSTER_RESPONSE_RETRY_SECONDS);
        if allowed {
            state.last_roster_responses.insert(key, now);
        }
        allowed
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

    /// Schedule an announcement when a new relay stream becomes available.
    pub fn request_local_announcement(&self) {
        self.state.lock().local_schedule.response_pending = true;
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

    pub fn pending_inbound_invite_count(&self) -> Option<usize> {
        self.state
            .try_lock()
            .map(|state| state.inbound_invites.len())
    }

    pub fn take_inbound_invite(&self, request_id: &str) -> Option<NearbyInviteRequest> {
        self.state.lock().inbound_invites.remove(request_id)
    }

    pub fn complete_outbound_invite(&self, invite_id: &str) {
        self.state.lock().outbound_invites.remove(invite_id);
    }

    pub fn publish_packet(&self, body: discovery_packet::Body) -> bool {
        let Some(body) = SealedDiscovery::wrap(body) else {
            log::warn!("Refusing to publish a targeted discovery packet that cannot be sealed");
            return false;
        };
        let kind = match &body {
            discovery_packet::Body::Announcement(_) => "announcement",
            discovery_packet::Body::Invite(_) => "invite",
            discovery_packet::Body::Presence(_) => "presence",
            discovery_packet::Body::InviteDecision(_) => "invite-decision",
            discovery_packet::Body::GroupEvent(_) => "group-event",
            discovery_packet::Body::Sealed(_) => "sealed",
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

    pub fn publish_group_presence(&self, identity: &Identity, group: &Group, now: u64) -> bool {
        super::group_presence_packets(identity, [group.id], now)
            .into_iter()
            .all(|presence| {
                SealedDiscovery::for_group(discovery_packet::Body::Presence(presence), group)
                    .is_some_and(|body| self.publish_packet(body))
            })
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
        inviter_signing_public_key: &[u8; 32],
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
        decision.sign(identity);
        match SealedDiscovery::for_device(
            discovery_packet::Body::InviteDecision(decision),
            inviter_signing_public_key,
        ) {
            Some(body) => {
                self.publish_packet(body);
            }
            None => log::warn!("Unable to seal an invite decision for its inviter"),
        }
    }

    pub fn maintain_local(
        &self,
        identity: &Identity,
        groups: &Groups,
        _location_reporting_enabled: bool,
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
            let presence_due = identity_changed
                || now.saturating_sub(schedule.last_presence_at) >= PRESENCE_REFRESH_INTERVAL_SECS;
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
                        (member.status == MemberStatus::Active
                            && (identity_changed
                                || !schedule.last_group_activity.get(&group.id).is_some_and(
                                    |observed_at| {
                                        now.saturating_sub(*observed_at)
                                            < PRESENCE_REFRESH_INTERVAL_SECS
                                    },
                                )))
                        .then_some(group)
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
            presence_groups
                .into_iter()
                .all(|group| self.publish_group_presence(identity, group, now))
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
    platform::try_get_platform_context().map(|context| context.discovery.clone())
}
