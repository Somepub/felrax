use crate::{
    diagnostics::short_binary_id,
    felrax_discovery::{
        DeviceAnnouncement, DiscoveryGroupMember, DiscoveryPacket,
        GroupPresence as WireGroupPresence, InviteDecision, KeyPackageRequest, KeyPackageResponse,
        NearbyInvite, discovery_packet,
    },
    felrax_message::{DiscoveryPayload, Envelope, Version, envelope},
    group::{self, GroupId, GroupMember, MemberRole, MemberStatus, presence::GroupPresence},
    network,
    profile::{Groups, Identity, ProfileStoreHandle, uid_for_public_key},
    time,
};
use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
use parking_lot::Mutex;
use prost::Message;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

const KEY_PACKAGE_REQUEST_TTL_SECONDS: u64 = 60;
const KEY_PACKAGE_RETRY_DELAYS_SECONDS: [u64; 5] = [1, 3, 7, 15, 30];
const INVITE_DECISION_TTL_SECONDS: u64 = 60;
const INVITE_DECISION_RETRY_DELAYS_SECONDS: [u64; 4] = [2, 5, 10, 20];
const OUTBOUND_INVITE_TTL_SECONDS: u64 = 600;
const OUTBOUND_INVITE_RETRY_DELAYS_SECONDS: [u64; 6] = [2, 5, 10, 20, 30, 60];

#[derive(Debug, Clone)]
pub struct PendingKeyPackageRequest {
    pub device: NearbyDevice,
    pub group_id: GroupId,
    request: KeyPackageRequest,
    attempts: usize,
    next_retry_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NearbyDevice {
    pub discovery_id: String,
    pub device_id: String,
    pub display_name: String,
    pub signing_public_key: [u8; 32],
    pub encryption_public_key: [u8; 32],
    pub capabilities: Vec<String>,
    pub expires_at: u64,
    #[serde(default)]
    pub signature: Vec<u8>,
}

impl NearbyDevice {
    pub fn sign(&mut self, identity: &Identity) {
        self.signing_public_key = identity.signing_public_key();
        self.encryption_public_key = identity.encryption_public_key();
        self.signature = identity.sign_bytes(&self.signing_bytes()).to_vec();
    }

    pub fn verify(&self) -> bool {
        if self.device_id != uid_for_public_key(&self.signing_public_key) {
            return false;
        }

        let Ok(key) = VerifyingKey::from_bytes(&self.signing_public_key) else {
            return false;
        };

        let Ok(signature): Result<[u8; 64], _> = self.signature.as_slice().try_into() else {
            return false;
        };

        key.verify(&self.signing_bytes(), &Signature::from_bytes(&signature))
            .is_ok()
    }

    fn signing_bytes(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.signature.clear();

        serde_json::to_vec(&unsigned).unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NearbyInviteRequest {
    pub request_id: String,
    pub invite_id: String,
    pub discovery_id: String,

    #[serde(with = "super::group_id_serde")]
    pub group_id: u128,

    pub commit: Vec<u8>,
    pub welcome: Vec<u8>,
    pub group_name: String,
    pub owner_device_id: String,
    pub members: BTreeMap<String, GroupMember>,
    pub sender_device_id: String,
    pub sender_signing_public_key: [u8; 32],

    #[serde(default)]
    pub signature: Vec<u8>,
}

impl NearbyInviteRequest {
    pub fn sign(&mut self, identity: &Identity) {
        self.sender_device_id = identity.device_id().to_owned();
        self.sender_signing_public_key = identity.signing_public_key();
        self.signature = identity.sign_bytes(&self.signing_bytes()).to_vec();
    }

    pub fn verify(&self) -> bool {
        if self.invite_id.is_empty() {
            return false;
        }
        if self.sender_device_id != uid_for_public_key(&self.sender_signing_public_key) {
            return false;
        }

        let Some(sender) = self.members.get(&self.sender_device_id) else {
            return false;
        };

        if !sender.role.can_manage_members()
            || sender.status != MemberStatus::Active
            || sender.signing_public_key != self.sender_signing_public_key
        {
            return false;
        }

        let Ok(key) = VerifyingKey::from_bytes(&self.sender_signing_public_key) else {
            return false;
        };

        let Ok(signature): Result<[u8; 64], _> = self.signature.as_slice().try_into() else {
            return false;
        };

        key.verify(&self.signing_bytes(), &Signature::from_bytes(&signature))
            .is_ok()
    }

    fn signing_bytes(&self) -> Vec<u8> {
        #[derive(Serialize)]
        struct SignedMember<'a> {
            device_id: &'a str,
            display_name: &'a str,
            signing_public_key: &'a [u8; 32],
            encryption_public_key: &'a [u8; 32],
            role: MemberRole,
            joined_at: u64,
        }

        #[derive(Serialize)]
        struct SignedInvite<'a> {
            invite_id: &'a str,
            discovery_id: &'a str,
            group_id: u128,
            commit: &'a [u8],
            welcome: &'a [u8],
            group_name: &'a str,
            owner_device_id: &'a str,
            members: Vec<SignedMember<'a>>,
            sender_device_id: &'a str,
            sender_signing_public_key: &'a [u8; 32],
        }

        let members = self
            .members
            .values()
            .map(|member| SignedMember {
                device_id: &member.device_id,
                display_name: &member.display_name,
                signing_public_key: &member.signing_public_key,
                encryption_public_key: &member.encryption_public_key,
                role: member.role,
                joined_at: member.joined_at,
            })
            .collect();

        serde_json::to_vec(&SignedInvite {
            invite_id: &self.invite_id,
            discovery_id: &self.discovery_id,
            group_id: self.group_id,
            commit: &self.commit,
            welcome: &self.welcome,
            group_name: &self.group_name,
            owner_device_id: &self.owner_device_id,
            members,
            sender_device_id: &self.sender_device_id,
            sender_signing_public_key: &self.sender_signing_public_key,
        })
        .unwrap_or_default()
    }

    fn to_proto(&self) -> NearbyInvite {
        NearbyInvite {
            discovery_id: self.discovery_id.clone(),
            group_id: self.group_id.to_be_bytes().to_vec(),
            commit: self.commit.clone(),
            welcome: self.welcome.clone(),
            group_name: self.group_name.clone(),
            owner_device_id: self.owner_device_id.clone(),
            members: self
                .members
                .values()
                .map(|member| DiscoveryGroupMember {
                    device_id: member.device_id.clone(),
                    display_name: member.display_name.clone(),
                    signing_public_key: member.signing_public_key.to_vec(),
                    encryption_public_key: member.encryption_public_key.to_vec(),
                    role: match member.role {
                        MemberRole::Owner => 1,
                        MemberRole::Admin => 2,
                        MemberRole::Member => 3,
                        MemberRole::Observer => 4,
                    },
                    joined_at: member.joined_at,
                    status: match member.status {
                        MemberStatus::Pending => 1,
                        MemberStatus::Active => 2,
                        MemberStatus::Revoked => 3,
                    },
                    invite_id: member.invite_id.clone().unwrap_or_default(),
                })
                .collect(),
            sender_device_id: self.sender_device_id.clone(),
            sender_signing_public_key: self.sender_signing_public_key.to_vec(),
            signature: self.signature.clone(),
            invite_id: self.invite_id.clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct PendingInviteDecision {
    decision: InviteDecision,
    attempts: usize,
    next_retry_at: u64,
}

#[derive(Debug, Clone)]
struct PendingOutboundInvite {
    request: NearbyInviteRequest,
    expires_at: u64,
    attempts: usize,
    next_retry_at: u64,
}

#[derive(Debug, Default)]
pub struct DiscoveryRegistry {
    devices: BTreeMap<String, NearbyDevice>,
}

static NEARBY_DEVICES: LazyLock<Mutex<DiscoveryRegistry>> =
    LazyLock::new(|| Mutex::new(DiscoveryRegistry::default()));

static PENDING_INVITE_REQUESTS: LazyLock<Mutex<Vec<NearbyInviteRequest>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

static INBOUND_INVITES: LazyLock<Mutex<Vec<NearbyInviteRequest>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

static LOCAL_DISCOVERY_IDS: LazyLock<Mutex<BTreeSet<String>>> =
    LazyLock::new(|| Mutex::new(BTreeSet::new()));
static PENDING_KEY_PACKAGES: LazyLock<Mutex<BTreeMap<Vec<u8>, PendingKeyPackageRequest>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static KEY_PACKAGE_RESPONSES: LazyLock<Mutex<BTreeMap<Vec<u8>, KeyPackageResponse>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static OUTBOUND_INVITE_DECISIONS: LazyLock<Mutex<BTreeMap<String, PendingInviteDecision>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static OUTBOUND_INVITES: LazyLock<Mutex<BTreeMap<String, PendingOutboundInvite>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static RESOLVED_INBOUND_INVITES: LazyLock<Mutex<BTreeMap<String, u64>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static LOCAL_DISCOVERY: LazyLock<Mutex<LocalDiscoverySchedule>> =
    LazyLock::new(|| Mutex::new(LocalDiscoverySchedule::default()));

#[derive(Default)]
struct LocalDiscoverySchedule {
    discovery_id: String,
    device_id: String,
    last_announcement_at: u64,
    response_pending: bool,
    last_response_at: u64,
    answered_discovery_ids: BTreeSet<String>,
}

pub fn maintain_local(identity: &Identity, groups: &Groups, now: u64) {
    let mut schedule = LOCAL_DISCOVERY.lock();
    schedule.device_id = identity.device_id().to_owned();
    if schedule.discovery_id.is_empty() {
        schedule.discovery_id = uuid::Uuid::new_v4().to_string();
    }
    let periodic_due = now.saturating_sub(schedule.last_announcement_at) >= 360;
    let response_due =
        schedule.response_pending && now.saturating_sub(schedule.last_response_at) >= 2;
    if !(periodic_due || response_due) {
        return;
    }
    let mut announcement = NearbyDevice {
        discovery_id: schedule.discovery_id.clone(),
        device_id: identity.device_id().to_owned(),
        display_name: identity.callsign.clone(),
        signing_public_key: identity.signing_public_key(),
        encryption_public_key: identity.encryption_public_key(),
        capabilities: vec!["network".to_owned(), "presence".to_owned()],
        expires_at: now + 600,
        signature: Vec::new(),
    };
    announcement.sign(identity);
    register_local_discovery_id(announcement.discovery_id.clone());
    publish_packet(discovery_packet::Body::Announcement(DeviceAnnouncement {
        discovery_id: announcement.discovery_id,
        device_id: announcement.device_id,
        display_name: announcement.display_name,
        signing_public_key: announcement.signing_public_key.to_vec(),
        encryption_public_key: announcement.encryption_public_key.to_vec(),
        capabilities: announcement.capabilities,
        expires_at: announcement.expires_at,
        signature: announcement.signature,
    }));
    schedule.last_announcement_at = now;
    if response_due {
        schedule.last_response_at = now;
        schedule.response_pending = false;
    }
    if periodic_due {
        for group in groups.entries.values() {
            let Some(member) = group.members.get(identity.device_id()) else {
                continue;
            };
            if member.status != MemberStatus::Active {
                continue;
            }
            let mut presence = GroupPresence {
                group_id: group.id,
                device_id: identity.device_id().to_owned(),
                display_name: identity.callsign.clone(),
                capabilities: vec!["network".to_owned()],
                app_version: env!("CARGO_PKG_VERSION").to_owned(),
                observed_at: now,
                expires_at: now + 75,
                invite_id: None,
                signing_public_key: [0; 32],
                encryption_public_key: [0; 32],
                signature: Vec::new(),
            };
            presence.sign(identity);
            publish_packet(discovery_packet::Body::Presence(WireGroupPresence {
                group_id: presence.group_id.to_be_bytes().to_vec(),
                device_id: presence.device_id,
                display_name: presence.display_name,
                capabilities: presence.capabilities,
                app_version: presence.app_version,
                observed_at: presence.observed_at,
                expires_at: presence.expires_at,
                invite_id: presence.invite_id,
                signing_public_key: presence.signing_public_key.to_vec(),
                encryption_public_key: presence.encryption_public_key.to_vec(),
                signature: presence.signature,
            }));
        }
    }
}

pub fn observe_remote_announcement(discovery_id: &str, device_id: &str) {
    let mut schedule = LOCAL_DISCOVERY.lock();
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

pub fn publish_packet(body: discovery_packet::Body) {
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
        packet_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
        body: Some(body),
    };
    let packet = packet.encode_to_vec();
    let payload_size = packet.len();
    let envelope = Envelope {
        version: Version::Version1 as i32,
        transport_uid: uuid::Uuid::new_v4().as_bytes().to_vec(),
        group_id: vec![0; 16],
        body: Some(envelope::Body::Discovery(DiscoveryPayload { packet })),
    };
    log::debug!(
        "APP TX discovery={} message={} payload={}B env={}B",
        kind,
        short_binary_id(&envelope.transport_uid),
        payload_size,
        envelope.encoded_len()
    );
    network::publish(envelope);
}

pub fn begin_key_package_request(
    identity: &Identity,
    device: NearbyDevice,
    group_id: GroupId,
    now: u64,
) -> Vec<u8> {
    let request = request_key_package(identity, device, group_id, now);
    let request_id = request.request_id.clone();
    publish_packet(discovery_packet::Body::KeyPackageRequest(request));
    request_id
}

pub fn request_key_package(
    identity: &Identity,
    device: NearbyDevice,
    group_id: GroupId,
    now: u64,
) -> KeyPackageRequest {
    let mut request = KeyPackageRequest {
        request_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
        target_discovery_id: device.discovery_id.clone(),
        requester_device_id: identity.device_id().to_owned(),
        group_id: group_id.to_be_bytes().to_vec(),
        expires_at: now.saturating_add(KEY_PACKAGE_REQUEST_TTL_SECONDS),
        requester_signing_public_key: identity.signing_public_key().to_vec(),
        signature: Vec::new(),
    };
    request.signature = identity.sign_bytes(&request.encode_to_vec()).to_vec();
    PENDING_KEY_PACKAGES.lock().insert(
        request.request_id.clone(),
        PendingKeyPackageRequest {
            device,
            group_id,
            request: request.clone(),
            attempts: 1,
            next_retry_at: now.saturating_add(KEY_PACKAGE_RETRY_DELAYS_SECONDS[0]),
        },
    );
    request
}

pub fn verify_key_package_request(request: &KeyPackageRequest, now: u64) -> bool {
    if request.request_id.len() != 16
        || request.group_id.len() != 16
        || request.target_discovery_id.is_empty()
        || request.expires_at < now
        || request.expires_at > now.saturating_add(KEY_PACKAGE_REQUEST_TTL_SECONDS * 2)
    {
        return false;
    }
    let Ok(key): Result<[u8; 32], _> = request.requester_signing_public_key.as_slice().try_into()
    else {
        return false;
    };
    if uid_for_public_key(&key) != request.requester_device_id {
        return false;
    }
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
    if !is_local_discovery_id(&request.target_discovery_id)
        || !verify_key_package_request(request, now)
    {
        return Ok(None);
    }

    let mut responses = KEY_PACKAGE_RESPONSES.lock();
    responses.retain(|_, response| response.expires_at >= now);
    if let Some(response) = responses.get(&request.request_id) {
        return Ok(Some(response.clone()));
    }

    let response = profile_store.edit(|profile| {
        let key_package = group::mls::generate_key_package(&mut profile.identity)?;
        let mut response = KeyPackageResponse {
            request_id: request.request_id.clone(),
            requester_device_id: request.requester_device_id.clone(),
            responder_device_id: String::new(),
            key_package,
            expires_at: request.expires_at,
            responder_signing_public_key: Vec::new(),
            signature: Vec::new(),
        };
        sign_key_package_response(&profile.identity, &mut response);
        anyhow::Ok(response)
    })?;
    responses.insert(request.request_id.clone(), response.clone());
    Ok(Some(response))
}

pub fn sign_key_package_response(identity: &Identity, response: &mut KeyPackageResponse) {
    response.responder_device_id = identity.device_id().to_owned();
    response.responder_signing_public_key = identity.signing_public_key().to_vec();
    response.signature.clear();
    response.signature = identity.sign_bytes(&response.encode_to_vec()).to_vec();
}

pub fn take_key_package_response(
    response: &KeyPackageResponse,
    now: u64,
) -> Option<PendingKeyPackageRequest> {
    let mut requests = PENDING_KEY_PACKAGES.lock();
    let pending = requests.get(&response.request_id)?.clone();
    if response.expires_at < now
        || pending.request.expires_at < now
        || response.expires_at > pending.request.expires_at
        || response.requester_device_id != pending.request.requester_device_id
        || response.responder_device_id != pending.device.device_id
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

pub fn retry_key_package_requests(now: u64) -> Vec<KeyPackageRequest> {
    let mut pending = PENDING_KEY_PACKAGES.lock();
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

pub fn publish_invite_decision(
    identity: &Identity,
    invite_id: &str,
    group_id: GroupId,
    accepted: bool,
    now: u64,
) {
    RESOLVED_INBOUND_INVITES.lock().insert(
        invite_id.to_owned(),
        now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
    );
    let mut decision = InviteDecision {
        invite_id: invite_id.to_owned(),
        group_id: group_id.to_be_bytes().to_vec(),
        device_id: identity.device_id().to_owned(),
        accepted,
        decided_at: now,
        expires_at: now.saturating_add(INVITE_DECISION_TTL_SECONDS),
        signing_public_key: identity.signing_public_key().to_vec(),
        signature: Vec::new(),
    };
    sign_invite_decision(identity, &mut decision);
    OUTBOUND_INVITE_DECISIONS.lock().insert(
        invite_id.to_owned(),
        PendingInviteDecision {
            decision: decision.clone(),
            attempts: 1,
            next_retry_at: now.saturating_add(INVITE_DECISION_RETRY_DELAYS_SECONDS[0]),
        },
    );
    publish_packet(discovery_packet::Body::InviteDecision(decision));
}

fn sign_invite_decision(identity: &Identity, decision: &mut InviteDecision) {
    decision.device_id = identity.device_id().to_owned();
    decision.signing_public_key = identity.signing_public_key().to_vec();
    decision.signature.clear();
    decision.signature = identity.sign_bytes(&decision.encode_to_vec()).to_vec();
}

pub fn verify_invite_decision(decision: &InviteDecision, now: u64) -> bool {
    if decision.invite_id.is_empty()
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
    if uid_for_public_key(&key) != decision.device_id {
        return false;
    }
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

pub fn retry_invite_decisions(now: u64) -> Vec<InviteDecision> {
    let mut pending = OUTBOUND_INVITE_DECISIONS.lock();
    pending.retain(|_, decision| decision.decision.expires_at >= now);
    let mut retries = Vec::new();
    for decision in pending.values_mut() {
        if decision.attempts > INVITE_DECISION_RETRY_DELAYS_SECONDS.len()
            || now < decision.next_retry_at
        {
            continue;
        }
        retries.push(decision.decision.clone());
        decision.attempts += 1;
        decision.next_retry_at = decision.next_retry_at.saturating_add(
            INVITE_DECISION_RETRY_DELAYS_SECONDS
                .get(decision.attempts - 1)
                .copied()
                .unwrap_or(INVITE_DECISION_TTL_SECONDS),
        );
    }
    retries
}

pub fn retry_outbound_invites(now: u64) -> Vec<NearbyInvite> {
    let mut pending = OUTBOUND_INVITES.lock();
    pending.retain(|_, invite| invite.expires_at >= now);
    let mut retries = Vec::new();
    for invite in pending.values_mut() {
        if now < invite.next_retry_at {
            continue;
        }
        retries.push(invite.request.to_proto());
        invite.attempts += 1;
        let delay = OUTBOUND_INVITE_RETRY_DELAYS_SECONDS
            .get(invite.attempts - 1)
            .copied()
            .unwrap_or(60);
        invite.next_retry_at = now.saturating_add(delay);
    }
    retries
}

pub fn complete_outbound_invite(invite_id: &str) {
    OUTBOUND_INVITES.lock().remove(invite_id);
}

pub fn invite_workflow_pending(discovery_id: &str, group_id: GroupId) -> bool {
    let now = time::now_ts().seconds.max(0) as u64;
    let awaiting_key_package = PENDING_KEY_PACKAGES.lock().values().any(|request| {
        request.request.expires_at >= now
            && request.group_id == group_id
            && request.device.discovery_id == discovery_id
    });
    awaiting_key_package
        || PENDING_INVITE_REQUESTS
            .lock()
            .iter()
            .any(|request| request.group_id == group_id && request.discovery_id == discovery_id)
}

pub fn register_local_discovery_id(discovery_id: String) {
    LOCAL_DISCOVERY_IDS.lock().insert(discovery_id);
}

pub fn is_local_discovery_id(discovery_id: &str) -> bool {
    LOCAL_DISCOVERY_IDS.lock().contains(discovery_id)
}

pub fn announce(device: NearbyDevice) {
    NEARBY_DEVICES.lock().announce(device);
}

pub fn visible(now: u64) -> Vec<NearbyDevice> {
    NEARBY_DEVICES.lock().visible(now)
}

pub fn remove(discovery_id: &str) -> Option<NearbyDevice> {
    NEARBY_DEVICES.lock().remove(discovery_id)
}

pub fn request_invite_after_commit(request: NearbyInviteRequest) {
    PENDING_INVITE_REQUESTS.lock().push(request);
}

pub fn commit_accepted(commit: &[u8]) -> Vec<NearbyInviteRequest> {
    let mut pending = PENDING_INVITE_REQUESTS.lock();
    let mut ready = Vec::new();
    let mut index = 0;

    while index < pending.len() {
        if pending[index].commit == commit {
            ready.push(pending.remove(index));
        } else {
            index += 1;
        }
    }

    drop(pending);

    let now = time::now_ts().seconds.max(0) as u64;
    for request in &ready {
        OUTBOUND_INVITES.lock().insert(
            request.invite_id.clone(),
            PendingOutboundInvite {
                request: request.clone(),
                expires_at: now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
                attempts: 1,
                next_retry_at: now.saturating_add(OUTBOUND_INVITE_RETRY_DELAYS_SECONDS[0]),
            },
        );
        publish_packet(discovery_packet::Body::Invite(request.to_proto()));
    }

    ready
}

pub fn discard_pending_invites(group_id: u128) {
    PENDING_INVITE_REQUESTS
        .lock()
        .retain(|request| request.group_id != group_id);
}

pub fn stage_inbound_invite(request: NearbyInviteRequest) {
    if request.verify() {
        let now = time::now_ts().seconds.max(0) as u64;
        let mut resolved = RESOLVED_INBOUND_INVITES.lock();
        resolved.retain(|_, expires_at| *expires_at >= now);
        if resolved.contains_key(&request.invite_id) {
            return;
        }
        drop(resolved);
        log::trace!(
            "Staging inbound MLS invite group={} name=\"{}\" sender={}",
            group::display_group_id(request.group_id),
            request.group_name,
            request.sender_device_id
        );

        let mut invites = INBOUND_INVITES.lock();
        if let Some(existing) = invites
            .iter_mut()
            .find(|existing| existing.invite_id == request.invite_id)
        {
            *existing = request;
        } else {
            invites.push(request);
        }
    } else {
        log::warn!("Dropping nearby invite with an invalid owner signature");
    }
}

pub fn pending_inbound_invites() -> Vec<NearbyInviteRequest> {
    INBOUND_INVITES.lock().clone()
}

pub fn take_inbound_invite(request_id: &str) -> Option<NearbyInviteRequest> {
    let mut invites = INBOUND_INVITES.lock();

    let index = invites
        .iter()
        .position(|invite| invite.request_id == request_id)?;

    Some(invites.remove(index))
}

pub fn accept_inbound_invite(
    profile_store: &ProfileStoreHandle,
    request_id: &str,
) -> anyhow::Result<u128> {
    let request = take_inbound_invite(request_id)
        .ok_or_else(|| anyhow::anyhow!("inbound invite not found: {request_id}"))?;

    let group_id = request.group_id;

    log::trace!(
        "Accepting inbound MLS invite group={} name=\"{}\" request={}",
        group::display_group_id(group_id),
        request.group_name,
        request_id
    );

    let result = profile_store.edit(|profile| -> anyhow::Result<(u64, Identity)> {
        let state = group::mls::join_group(&mut profile.identity, &request.welcome)?;

        if state.group_id != group_id {
            anyhow::bail!(
                "MLS Welcome group ID mismatch: expected {}, got {}",
                group::display_group_id(group_id),
                group::display_group_id(state.group_id)
            );
        }

        let local_member = GroupMember::from_identity(&profile.identity, MemberRole::Member);
        let local_group_id =
            profile
                .groups
                .add_with_id(group_id, request.group_name.clone(), &profile.identity);

        let joined = profile
            .groups
            .entries
            .values_mut()
            .find(|group| group.id == local_group_id)
            .ok_or_else(|| anyhow::anyhow!("joined group was not created"))?;

        joined.key_epoch = state.epoch;
        joined.owner_device_id = request.owner_device_id.clone();

        joined.enabled = true;
        joined.send = true;
        joined.receive = true;

        joined.members.clear();

        for member in request.members.values() {
            joined.add_or_update_member(member.clone());
        }
        joined.add_or_update_member(local_member);

        Ok((state.epoch, profile.identity.clone()))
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

            Ok(group_id)
        }

        Err(error) => {
            // Put the invite back so a transient/profile/MLS failure does not
            // permanently consume the user's invitation.
            INBOUND_INVITES.lock().push(request);

            log::warn!(
                "Failed to accept inbound MLS invite group={}: {}",
                group::display_group_id(group_id),
                error
            );

            Err(error)
        }
    }
}

impl DiscoveryRegistry {
    pub fn announce(&mut self, device: NearbyDevice) {
        self.devices.retain(|discovery_id, existing| {
            discovery_id == &device.discovery_id || existing.device_id != device.device_id
        });
        self.devices.insert(device.discovery_id.clone(), device);
    }

    pub fn visible(&mut self, now: u64) -> Vec<NearbyDevice> {
        self.devices.retain(|_, device| now <= device.expires_at);
        self.devices.values().cloned().collect()
    }

    pub fn remove(&mut self, discovery_id: &str) -> Option<NearbyDevice> {
        self.devices.remove(discovery_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nearby(identity: &Identity, discovery_id: &str, expires_at: u64) -> NearbyDevice {
        let mut device = NearbyDevice {
            discovery_id: discovery_id.to_owned(),
            device_id: identity.device_id().to_owned(),
            display_name: identity.callsign.clone(),
            signing_public_key: [0; 32],
            encryption_public_key: [0; 32],
            capabilities: vec!["network".to_owned(), "presence".to_owned()],
            expires_at,
            signature: Vec::new(),
        };
        device.sign(identity);
        device
    }

    fn encoded_sizes(body: discovery_packet::Body) -> (usize, usize) {
        let packet = DiscoveryPacket {
            version: 1,
            packet_id: vec![7; 16],
            body: Some(body),
        };
        let envelope = Envelope {
            version: Version::Version1 as i32,
            transport_uid: vec![8; 16],
            group_id: vec![0; 16],
            body: Some(envelope::Body::Discovery(DiscoveryPayload {
                packet: packet.encode_to_vec(),
            })),
        };
        (packet.encoded_len(), envelope.encoded_len())
    }

    #[test]
    fn announcement_signature_binds_identity_and_contents() {
        let identity = Identity::generate();

        let mut device = nearby(&identity, "rotating-id", 100);

        assert!(device.verify());

        device.display_name.push_str(" tampered");

        assert!(!device.verify());
    }

    #[test]
    fn a_new_discovery_id_replaces_the_same_device() {
        let identity = Identity::generate();
        let mut registry = DiscoveryRegistry::default();
        registry.announce(nearby(&identity, "old", 200));
        registry.announce(nearby(&identity, "new", 300));

        let visible = registry.visible(100);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].discovery_id, "new");
    }

    #[test]
    fn invalid_key_package_response_does_not_consume_pending_request() {
        let requester = Identity::generate();
        let responder = Identity::generate();
        let device = nearby(&responder, "target", 200);
        let request = request_key_package(&requester, device, 42, 100);
        let mut response = KeyPackageResponse {
            request_id: request.request_id.clone(),
            requester_device_id: requester.device_id().to_owned(),
            responder_device_id: String::new(),
            key_package: vec![1, 2, 3],
            expires_at: request.expires_at,
            responder_signing_public_key: Vec::new(),
            signature: Vec::new(),
        };
        sign_key_package_response(&responder, &mut response);

        let mut tampered = response.clone();
        tampered.key_package.push(4);
        assert!(take_key_package_response(&tampered, 101).is_none());
        assert!(take_key_package_response(&response, 101).is_some());
    }

    #[test]
    fn recurring_announcement_envelope_stays_small() {
        use crate::felrax_discovery::DeviceAnnouncement;

        let identity = Identity::generate();
        let device = nearby(&identity, "00000000-0000-0000-0000-000000000000", 700);
        let (packet_size, envelope_size) =
            encoded_sizes(discovery_packet::Body::Announcement(DeviceAnnouncement {
                discovery_id: device.discovery_id,
                device_id: device.device_id,
                display_name: device.display_name,
                signing_public_key: device.signing_public_key.to_vec(),
                encryption_public_key: device.encryption_public_key.to_vec(),
                capabilities: device.capabilities,
                expires_at: device.expires_at,
                signature: device.signature,
            }));

        println!(
            "discovery packet={} envelope={}",
            packet_size, envelope_size
        );
        assert!(packet_size <= 384);
        assert!(envelope_size <= 430);
    }

    #[test]
    fn targeted_key_package_exchange_has_bounded_packets() {
        let requester = Identity::generate();
        let mut responder = Identity::generate();
        let device = nearby(&responder, "00000000-0000-0000-0000-000000000000", 700);
        let request = request_key_package(&requester, device, 42, 100);
        let key_package = group::mls::generate_key_package(&mut responder).unwrap();
        let mut response = KeyPackageResponse {
            request_id: request.request_id.clone(),
            requester_device_id: requester.device_id().to_owned(),
            responder_device_id: String::new(),
            key_package,
            expires_at: request.expires_at,
            responder_signing_public_key: Vec::new(),
            signature: Vec::new(),
        };
        sign_key_package_response(&responder, &mut response);

        let request_sizes = encoded_sizes(discovery_packet::Body::KeyPackageRequest(request));
        let response_sizes =
            encoded_sizes(discovery_packet::Body::KeyPackageResponse(response.clone()));
        println!(
            "key request packet={} envelope={}; response packet={} envelope={}",
            request_sizes.0, request_sizes.1, response_sizes.0, response_sizes.1
        );
        assert!(request_sizes.1 <= 320);
        assert!(response_sizes.1 <= 700);
        assert!(take_key_package_response(&response, 101).is_some());
    }

    #[test]
    fn invite_signature_binds_welcome_and_group_metadata() {
        let identity = Identity::generate();

        let owner = GroupMember::from_identity(&identity, MemberRole::Owner);

        let mut invite = NearbyInviteRequest {
            request_id: "local-request".to_owned(),
            invite_id: "invite-alpha".to_owned(),
            discovery_id: "recipient".to_owned(),
            group_id: 42,
            commit: vec![1, 2],
            welcome: vec![3, 4],
            group_name: "Alpha".to_owned(),
            owner_device_id: identity.device_id().to_owned(),
            members: BTreeMap::from([(owner.device_id.clone(), owner)]),
            sender_device_id: String::new(),
            sender_signing_public_key: [0; 32],
            signature: Vec::new(),
        };

        invite.sign(&identity);

        assert!(invite.verify());
        let proto = invite.to_proto();
        assert_eq!(proto.group_id, 42_u128.to_be_bytes());
        assert_eq!(proto.members.len(), 1);
        assert_eq!(proto.members[0].device_id, identity.device_id());
        assert_eq!(proto.members[0].role, 1);

        invite.request_id = "transport-generated-request".to_owned();

        assert!(invite.verify());

        invite.group_name = "Tampered".to_owned();

        assert!(!invite.verify());
    }

    #[test]
    fn invite_decision_is_small_and_binds_the_result() {
        let identity = Identity::generate();
        let mut decision = InviteDecision {
            invite_id: "invite-alpha".to_owned(),
            group_id: 42_u128.to_be_bytes().to_vec(),
            device_id: String::new(),
            accepted: true,
            decided_at: 100,
            expires_at: 160,
            signing_public_key: Vec::new(),
            signature: Vec::new(),
        };
        sign_invite_decision(&identity, &mut decision);

        assert!(verify_invite_decision(&decision, 101));
        let (_, envelope_size) =
            encoded_sizes(discovery_packet::Body::InviteDecision(decision.clone()));
        assert!(envelope_size <= 320);

        decision.accepted = false;
        assert!(!verify_invite_decision(&decision, 101));
    }
}
