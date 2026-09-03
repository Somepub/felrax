use crate::{
    diagnostics::short_binary_id,
    envelope::random_message_id,
    felrax_discovery::{
        DeviceAnnouncement, DiscoveryPacket, GroupInvite, GroupMemberSnapshot,
        GroupPresence as WireGroupPresence, InviteDecision, KeyPackageRequest, KeyPackageResponse,
        StaticGroupKeyPackage, discovery_packet,
    },
    felrax_message::{
        DiscoveryPayload, Envelope, GroupMemberRole, GroupMemberStatus,
        GroupProtocol as WireGroupProtocol, Version, envelope,
    },
    group::{
        self, GroupId, GroupMember, MemberRole, MemberStatus,
        presence::{DEFAULT_PRESENCE_TTL_SECS, PRESENCE_REFRESH_INTERVAL_SECS},
        static_key,
    },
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
const OUTBOUND_INVITE_TTL_SECONDS: u64 = 600;
const INVITE_CLOCK_SKEW_SECONDS: u64 = 300;
const OUTBOUND_INVITE_MANUAL_RETRY_AFTER_SECONDS: u64 = 60;
const ANNOUNCEMENT_INTERVAL_SECONDS: u64 = 360;
const PRESENCE_GROUPS_PER_PACKET: usize = 16;
const CAPABILITY_NETWORK: u32 = 1 << 0;
const CAPABILITY_PRESENCE: u32 = 1 << 1;
const MAX_DISPLAY_NAME_BYTES: usize = 64;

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StaticKeyPackageData {
    pub key_id: Vec<u8>,
    pub recipient_device_id: Vec<u8>,
    pub ephemeral_public_key: Vec<u8>,
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
    pub sender_signing_public_key: Vec<u8>,
    pub signature: Vec<u8>,
}

impl From<StaticGroupKeyPackage> for StaticKeyPackageData {
    fn from(p: StaticGroupKeyPackage) -> Self {
        Self {
            key_id: p.key_id,
            recipient_device_id: p.recipient_device_id,
            ephemeral_public_key: p.ephemeral_public_key,
            nonce: p.nonce,
            ciphertext: p.ciphertext,
            sender_signing_public_key: p.sender_signing_public_key,
            signature: p.signature,
        }
    }
}
impl From<StaticKeyPackageData> for StaticGroupKeyPackage {
    fn from(p: StaticKeyPackageData) -> Self {
        Self {
            key_id: p.key_id,
            recipient_device_id: p.recipient_device_id,
            ephemeral_public_key: p.ephemeral_public_key,
            nonce: p.nonce,
            ciphertext: p.ciphertext,
            sender_signing_public_key: p.sender_signing_public_key,
            signature: p.signature,
        }
    }
}

impl NearbyDevice {
    pub fn sign(&mut self, identity: &Identity) {
        self.signing_public_key = identity.signing_public_key();
        self.encryption_public_key = identity.encryption_public_key();
        self.signature = self
            .signing_bytes()
            .map(|bytes| identity.sign_bytes(&bytes).to_vec())
            .unwrap_or_default();
    }

    pub fn verify(&self) -> bool {
        if self.device_id != uid_for_public_key(&self.signing_public_key)
            || !valid_display_name(&self.display_name)
            || self.expires_at == 0
        {
            return false;
        }

        let Ok(key) = VerifyingKey::from_bytes(&self.signing_public_key) else {
            return false;
        };

        let Ok(signature): Result<[u8; 64], _> = self.signature.as_slice().try_into() else {
            return false;
        };

        self.signing_bytes().is_some_and(|bytes| {
            key.verify(&bytes, &Signature::from_bytes(&signature))
                .is_ok()
        })
    }

    fn signing_bytes(&self) -> Option<Vec<u8>> {
        Some(
            DeviceAnnouncement {
                discovery_id: uuid_bytes(&self.discovery_id)?,
                display_name: self.display_name.clone(),
                signing_public_key: self.signing_public_key.to_vec(),
                encryption_public_key: self.encryption_public_key.to_vec(),
                capability_flags: capability_flags(&self.capabilities),
                expires_at: self.expires_at,
                signature: Vec::new(),
            }
            .encode_to_vec(),
        )
    }

    fn to_proto(&self) -> Option<DeviceAnnouncement> {
        Some(DeviceAnnouncement {
            discovery_id: uuid_bytes(&self.discovery_id)?,
            display_name: self.display_name.clone(),
            signing_public_key: self.signing_public_key.to_vec(),
            encryption_public_key: self.encryption_public_key.to_vec(),
            capability_flags: capability_flags(&self.capabilities),
            expires_at: self.expires_at,
            signature: self.signature.clone(),
        })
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

    pub welcome: Vec<u8>,
    pub group_name: String,
    pub owner_device_id: String,
    pub members: BTreeMap<String, GroupMember>,
    pub sender_device_id: String,
    pub sender_signing_public_key: [u8; 32],
    pub target_signing_public_key: [u8; 32],
    pub expires_at: u64,
    #[serde(default)]
    pub protocol: group::GroupProtocol,
    #[serde(default)]
    pub static_key_packages: Vec<StaticKeyPackageData>,

    #[serde(default)]
    pub signature: Vec<u8>,
}

impl NearbyInviteRequest {
    pub fn sign(&mut self, identity: &Identity) {
        self.sender_device_id = identity.device_id().to_owned();
        self.sender_signing_public_key = identity.signing_public_key();
        if self.expires_at == 0 {
            self.expires_at = time::now_ts().seconds.max(0) as u64 + OUTBOUND_INVITE_TTL_SECONDS;
        }
        self.signature = self
            .signing_bytes()
            .map(|bytes| identity.sign_bytes(&bytes).to_vec())
            .unwrap_or_default();
    }

    pub fn verify(&self) -> bool {
        let now = time::now_ts().seconds.max(0) as u64;
        if self.invite_id.is_empty()
            || !invite_timestamp_valid(self.expires_at, now)
            || self.group_name.is_empty()
            || self.group_name.len() > 64
        {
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
            || !self.members.values().any(|member| {
                member.signing_public_key == self.target_signing_public_key
                    && member.status == MemberStatus::Pending
            })
            || !self.valid_members()
        {
            return false;
        }

        let Ok(key) = VerifyingKey::from_bytes(&self.sender_signing_public_key) else {
            return false;
        };

        let Ok(signature): Result<[u8; 64], _> = self.signature.as_slice().try_into() else {
            return false;
        };

        self.signing_bytes().is_some_and(|bytes| {
            key.verify(&bytes, &Signature::from_bytes(&signature))
                .is_ok()
        })
    }

    fn valid_members(&self) -> bool {
        let mut signing_keys = BTreeSet::new();
        let mut encryption_keys = BTreeSet::new();
        let mut owners = 0;
        for (device_id, member) in &self.members {
            if device_id != &member.device_id
                || device_id != &uid_for_public_key(&member.signing_public_key)
                || !valid_display_name(&member.display_name)
                || !signing_keys.insert(member.signing_public_key)
                || !encryption_keys.insert(member.encryption_public_key)
            {
                return false;
            }
            if member.role == MemberRole::Owner && member.status == MemberStatus::Active {
                owners += 1;
            }
        }
        owners == 1
            && self
                .members
                .get(&self.owner_device_id)
                .is_some_and(|member| {
                    member.role == MemberRole::Owner && member.status == MemberStatus::Active
                })
    }

    fn signing_bytes(&self) -> Option<Vec<u8>> {
        let mut proto = self.to_proto()?;
        proto.signature.clear();
        Some(proto.encode_to_vec())
    }

    fn to_proto(&self) -> Option<GroupInvite> {
        Some(GroupInvite {
            group_id: self.group_id.to_be_bytes().to_vec(),
            welcome: self.welcome.clone(),
            group_name: self.group_name.clone(),
            members: self
                .members
                .values()
                .map(|member| GroupMemberSnapshot {
                    display_name: member.display_name.clone(),
                    signing_public_key: member.signing_public_key.to_vec(),
                    encryption_public_key: member.encryption_public_key.to_vec(),
                    role: match member.role {
                        MemberRole::Owner => GroupMemberRole::GroupOwner,
                        MemberRole::Admin => GroupMemberRole::GroupAdmin,
                        MemberRole::Member => GroupMemberRole::GroupMember,
                        MemberRole::Observer => GroupMemberRole::GroupObserver,
                    }
                    .into(),
                    joined_at: member.joined_at,
                    status: match member.status {
                        MemberStatus::Pending => GroupMemberStatus::GroupPending,
                        MemberStatus::Active => GroupMemberStatus::GroupActive,
                        MemberStatus::Revoked => GroupMemberStatus::GroupRevoked,
                    }
                    .into(),
                })
                .collect(),
            sender_signing_public_key: self.sender_signing_public_key.to_vec(),
            signature: self.signature.clone(),
            invite_id: uuid_bytes(&self.invite_id)?,
            expires_at: self.expires_at,
            target_signing_public_key: self.target_signing_public_key.to_vec(),
            protocol: match self.protocol {
                group::GroupProtocol::Mls => WireGroupProtocol::Mls.into(),
                group::GroupProtocol::StaticGroupKey => WireGroupProtocol::StaticGroupKey.into(),
                group::GroupProtocol::TransportOnly => WireGroupProtocol::TransportOnly.into(),
            },
            static_key_packages: self
                .static_key_packages
                .clone()
                .into_iter()
                .map(Into::into)
                .collect(),
        })
    }
}

pub(crate) fn invite_timestamp_valid(expires_at: u64, now: u64) -> bool {
    expires_at.saturating_add(INVITE_CLOCK_SKEW_SECONDS) >= now
        && expires_at
            <= now
                .saturating_add(OUTBOUND_INVITE_TTL_SECONDS)
                .saturating_add(INVITE_CLOCK_SKEW_SECONDS)
}

#[derive(Debug, Clone)]
struct PendingOutboundInvite {
    request: NearbyInviteRequest,
    expires_at: u64,
    manual_retry_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundInviteRetry {
    Sent,
    Waiting { retry_at: u64 },
    Expired,
    Missing,
}

#[derive(Debug, Default)]
pub struct DiscoveryRegistry {
    devices: BTreeMap<String, NearbyDevice>,
}

static NEARBY_DEVICES: LazyLock<Mutex<DiscoveryRegistry>> =
    LazyLock::new(|| Mutex::new(DiscoveryRegistry::default()));

static INBOUND_INVITES: LazyLock<Mutex<Vec<NearbyInviteRequest>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

static LOCAL_DISCOVERY_IDS: LazyLock<Mutex<BTreeSet<String>>> =
    LazyLock::new(|| Mutex::new(BTreeSet::new()));
static PENDING_KEY_PACKAGES: LazyLock<Mutex<BTreeMap<Vec<u8>, PendingKeyPackageRequest>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static KEY_PACKAGE_RESPONSES: LazyLock<Mutex<BTreeMap<Vec<u8>, KeyPackageResponse>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static OUTBOUND_INVITES: LazyLock<Mutex<BTreeMap<String, PendingOutboundInvite>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
#[derive(Debug, Clone, Copy)]
struct ResolvedInvite {
    group_id: GroupId,
    accepted: bool,
    expires_at: u64,
}

static RESOLVED_INBOUND_INVITES: LazyLock<Mutex<BTreeMap<String, ResolvedInvite>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static LOCAL_DISCOVERY: LazyLock<Mutex<LocalDiscoverySchedule>> =
    LazyLock::new(|| Mutex::new(LocalDiscoverySchedule::default()));

#[derive(Default)]
struct LocalDiscoverySchedule {
    discovery_id: String,
    device_id: String,
    display_name: String,
    last_announcement_at: u64,
    last_presence_at: u64,
    response_pending: bool,
    last_response_at: u64,
    answered_discovery_ids: BTreeSet<String>,
    last_group_activity: BTreeMap<GroupId, u64>,
}

pub fn maintain_local(
    identity: &Identity,
    groups: &Groups,
    location_reporting_enabled: bool,
    now: u64,
) {
    let mut schedule = LOCAL_DISCOVERY.lock();
    let identity_changed =
        schedule.device_id != identity.device_id() || schedule.display_name != identity.callsign;
    schedule.device_id = identity.device_id().to_owned();
    schedule.display_name.clone_from(&identity.callsign);
    if schedule.discovery_id.is_empty() {
        schedule.discovery_id = uuid::Uuid::new_v4().to_string();
    }
    let announcement_due = identity_changed
        || now.saturating_sub(schedule.last_announcement_at) >= ANNOUNCEMENT_INTERVAL_SECONDS;
    let presence_due =
        now.saturating_sub(schedule.last_presence_at) >= PRESENCE_REFRESH_INTERVAL_SECS;
    let response_due =
        schedule.response_pending && now.saturating_sub(schedule.last_response_at) >= 2;
    if !(announcement_due || response_due || presence_due) {
        return;
    }
    if announcement_due || response_due {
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
        if let Some(announcement) = announcement.to_proto() {
            if publish_packet(discovery_packet::Body::Announcement(announcement)) {
                schedule.last_announcement_at = now;
            }
        } else {
            log::error!("Unable to encode local discovery announcement ID");
        }
    }
    if response_due {
        schedule.last_response_at = now;
        schedule.response_pending = false;
    }
    if presence_due {
        schedule.last_group_activity.retain(|_, observed_at| {
            now.saturating_sub(*observed_at) <= PRESENCE_REFRESH_INTERVAL_SECS
        });
        let mut presence_groups = Vec::new();
        for group in groups.entries.values() {
            let Some(member) = group.members.get(identity.device_id()) else {
                continue;
            };
            if member.status != MemberStatus::Active {
                continue;
            }
            if location_reporting_enabled && group.enabled && group.send && group.location_send {
                continue;
            }
            if schedule
                .last_group_activity
                .get(&group.id)
                .is_some_and(|observed_at| {
                    now.saturating_sub(*observed_at) < PRESENCE_REFRESH_INTERVAL_SECS
                })
            {
                continue;
            }
            presence_groups.push(group.id);
        }
        if publish_group_presence_for_groups(identity, presence_groups, now) {
            schedule.last_presence_at = now;
        }
    }
}

pub fn observe_local_group_activity(group_id: GroupId, now: u64) {
    let mut schedule = LOCAL_DISCOVERY.lock();
    schedule.last_group_activity.insert(group_id, now);
}

pub fn publish_group_presence(identity: &Identity, group_id: GroupId, now: u64) -> bool {
    publish_group_presence_for_groups(identity, [group_id], now)
}

pub fn publish_group_presence_for_groups(
    identity: &Identity,
    group_ids: impl IntoIterator<Item = GroupId>,
    now: u64,
) -> bool {
    let packets = group_presence_packets(identity, group_ids, now);
    let mut published = true;
    for presence in packets {
        published &= publish_packet(discovery_packet::Body::Presence(presence));
    }
    published
}

fn group_presence_packets(
    identity: &Identity,
    group_ids: impl IntoIterator<Item = GroupId>,
    now: u64,
) -> Vec<WireGroupPresence> {
    let mut group_ids = group_ids.into_iter().collect::<Vec<_>>();
    group_ids.sort_unstable();
    group_ids.dedup();
    group_ids
        .chunks(PRESENCE_GROUPS_PER_PACKET)
        .map(|group_ids| {
            let mut presence = WireGroupPresence {
                group_ids: group_ids
                    .iter()
                    .map(|group_id| group_id.to_be_bytes().to_vec())
                    .collect(),
                member_id: member_fingerprint(&identity.signing_public_key()).to_vec(),
                observed_at: now,
                expires_at: now + DEFAULT_PRESENCE_TTL_SECS,
                signature: Vec::new(),
            };
            presence.signature = identity
                .sign_bytes(&presence_signing_bytes(&presence))
                .to_vec();
            presence
        })
        .collect()
}

pub(crate) fn decode_presence_group_ids(presence: &WireGroupPresence) -> Option<Vec<GroupId>> {
    if presence.group_ids.is_empty() || presence.group_ids.len() > PRESENCE_GROUPS_PER_PACKET {
        return None;
    }
    let group_ids = presence
        .group_ids
        .iter()
        .map(|group_id| group::decode_group_id(group_id))
        .collect::<Option<Vec<_>>>()?;
    (group_ids.iter().all(|group_id| *group_id != group::UNSET)
        && group_ids.windows(2).all(|pair| pair[0] < pair[1]))
    .then_some(group_ids)
}

pub(crate) fn member_fingerprint(signing_public_key: &[u8; 32]) -> [u8; 8] {
    let mut prefix = [0u8; 8];
    let prefix_len = signing_public_key.len().min(prefix.len());
    prefix[..prefix_len].copy_from_slice(&signing_public_key[..prefix_len]);
    prefix
}

pub(crate) fn verify_group_presence(
    presence: &WireGroupPresence,
    signing_public_key: &[u8; 32],
) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(signing_public_key) else {
        return false;
    };
    let Ok(signature): Result<[u8; 64], _> = presence.signature.as_slice().try_into() else {
        return false;
    };
    key.verify(
        &presence_signing_bytes(presence),
        &Signature::from_bytes(&signature),
    )
    .is_ok()
}

fn presence_signing_bytes(presence: &WireGroupPresence) -> Vec<u8> {
    let mut unsigned = presence.clone();
    unsigned.signature.clear();
    unsigned.encode_to_vec()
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

pub fn publish_packet(body: discovery_packet::Body) -> bool {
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
    network::try_publish(envelope)
}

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
            group.protocol != group::GroupProtocol::Mls,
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
        let package = if group.protocol == group::GroupProtocol::StaticGroupKey {
            let key = group
                .static_key()
                .ok_or_else(|| anyhow::anyhow!("static key missing"))?;
            Some(static_key::wrap_key(
                &identity,
                group_id,
                key,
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
    let mut pending = PENDING_KEY_PACKAGES.lock();
    if let Some(existing) = pending.values().find(|request| {
        request.request.expires_at >= now
            && request.group_id == group_id
            && request.device.device_id == device.device_id
    }) {
        return (existing.request.clone(), false);
    }
    let mut request = KeyPackageRequest {
        request_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
        target_discovery_id: uuid_bytes(&device.discovery_id).unwrap_or_default(),
        group_id: group_id.to_be_bytes().to_vec(),
        expires_at: now.saturating_add(KEY_PACKAGE_REQUEST_TTL_SECONDS),
        requester_signing_public_key: identity.signing_public_key().to_vec(),
        signature: Vec::new(),
    };
    request.signature = identity.sign_bytes(&request.encode_to_vec()).to_vec();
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

    let mut responses = KEY_PACKAGE_RESPONSES.lock();
    responses.retain(|_, response| response.expires_at >= now);
    if let Some(response) = responses.get(&request.request_id) {
        return Ok(Some(response.clone()));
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
    responses.insert(request.request_id.clone(), response.clone());
    Ok(Some(response))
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
    let mut requests = PENDING_KEY_PACKAGES.lock();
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
        ResolvedInvite {
            group_id,
            accepted,
            expires_at: now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
        },
    );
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

fn sign_invite_decision(identity: &Identity, decision: &mut InviteDecision) {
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
    OUTBOUND_INVITES.lock().remove(invite_id);
}

pub fn outbound_invite_retry_at(invite_id: &str, now: u64) -> Option<u64> {
    let mut pending = OUTBOUND_INVITES.lock();
    let invite = pending.get(invite_id)?;
    if invite.expires_at < now {
        pending.remove(invite_id);
        return None;
    }
    Some(invite.manual_retry_at)
}

pub fn retry_outbound_invite(invite_id: &str, now: u64) -> OutboundInviteRetry {
    let (packet, retry_at) = {
        let mut pending = OUTBOUND_INVITES.lock();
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
    let now = time::now_ts().seconds.max(0) as u64;
    let awaiting_key_package = PENDING_KEY_PACKAGES.lock().values().any(|request| {
        request.request.expires_at >= now
            && request.group_id == group_id
            && request.device.discovery_id == discovery_id
    });
    awaiting_key_package
        || OUTBOUND_INVITES.lock().values().any(|invite| {
            invite.manual_retry_at > now
                && invite.request.group_id == group_id
                && invite.request.discovery_id == discovery_id
        })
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

pub fn start_outbound_invite(request: NearbyInviteRequest) {
    let now = time::now_ts().seconds.max(0) as u64;
    let Some(packet) = request.to_proto() else {
        log::error!("Unable to encode outbound invite identifiers");
        return;
    };
    let mut pending = OUTBOUND_INVITES.lock();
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
    if request.verify() {
        let now = time::now_ts().seconds.max(0) as u64;
        let mut resolved = RESOLVED_INBOUND_INVITES.lock();
        resolved.retain(|_, decision| decision.expires_at >= now);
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

pub fn resolved_invite_decision(invite_id: &str, now: u64) -> Option<(GroupId, bool)> {
    let mut resolved = RESOLVED_INBOUND_INVITES.lock();
    resolved.retain(|_, decision| decision.expires_at >= now);
    let decision = resolved.get(invite_id)?;
    Some((decision.group_id, decision.accepted))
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

    match accept_invite(profile_store, &request) {
        Ok(group_id) => Ok(group_id),
        Err(error) => {
            INBOUND_INVITES.lock().push(request);
            Err(error)
        }
    }
}

pub fn accept_invite(
    profile_store: &ProfileStoreHandle,
    request: &NearbyInviteRequest,
) -> anyhow::Result<u128> {
    anyhow::ensure!(request.verify(), "nearby invite owner signature is invalid");

    let group_id = request.group_id;

    log::trace!(
        "Accepting inbound {:?} invite group={} name=\"{}\" request={}",
        request.protocol,
        group::display_group_id(group_id),
        request.group_name,
        request.request_id
    );

    let result = profile_store.edit(|profile| -> anyhow::Result<(u64, Identity)> {
        let state = if request.protocol == group::GroupProtocol::Mls {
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
        if request.protocol == group::GroupProtocol::StaticGroupKey {
            let package = request
                .static_key_packages
                .iter()
                .map(|p| p.clone().into())
                .find(|package: &StaticGroupKeyPackage| {
                    package.recipient_device_id == identity.device_id().as_bytes()
                })
                .ok_or_else(|| anyhow::anyhow!("static group key package is missing"))?;
            anyhow::ensure!(
                static_key::verify_key_package_signature(
                    group_id,
                    &package,
                    &request.sender_signing_public_key
                ),
                "invalid static group key package"
            );
            joined.static_group_key = Some(static_key::unwrap_key(&identity, group_id, &package)?);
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

pub(crate) fn uuid_bytes(value: &str) -> Option<Vec<u8>> {
    uuid::Uuid::parse_str(value)
        .ok()
        .map(|value| value.as_bytes().to_vec())
}

pub(crate) fn uuid_string(value: &[u8]) -> Option<String> {
    uuid::Uuid::from_slice(value)
        .ok()
        .map(|value| value.to_string())
}

fn capability_flags(capabilities: &[String]) -> u32 {
    capabilities.iter().fold(0, |flags, capability| {
        flags
            | match capability.as_str() {
                "network" => CAPABILITY_NETWORK,
                "presence" => CAPABILITY_PRESENCE,
                _ => 0,
            }
    })
}

pub(crate) fn capabilities_from_flags(flags: u32) -> Vec<String> {
    let mut capabilities = Vec::new();
    if flags & CAPABILITY_NETWORK != 0 {
        capabilities.push("network".to_owned());
    }
    if flags & CAPABILITY_PRESENCE != 0 {
        capabilities.push("presence".to_owned());
    }
    capabilities
}

pub(crate) fn device_from_announcement(value: DeviceAnnouncement) -> Option<NearbyDevice> {
    let signing_public_key: [u8; 32] = value.signing_public_key.try_into().ok()?;
    let device = NearbyDevice {
        discovery_id: uuid_string(&value.discovery_id)?,
        device_id: uid_for_public_key(&signing_public_key),
        display_name: value.display_name,
        signing_public_key,
        encryption_public_key: value.encryption_public_key.try_into().ok()?,
        capabilities: capabilities_from_flags(value.capability_flags),
        expires_at: value.expires_at,
        signature: value.signature,
    };
    device.verify().then_some(device)
}

fn valid_display_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_DISPLAY_NAME_BYTES
        && !value.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISCOVERY_A: &str = "00000000-0000-0000-0000-000000000001";
    const DISCOVERY_B: &str = "00000000-0000-0000-0000-000000000002";
    const INVITE_A: &str = "00000000-0000-0000-0000-000000000003";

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
            body: Some(body),
        };
        let envelope = Envelope {
            version: Version::Version1 as i32,
            transport_uid: vec![8; 8],
            group_id: Vec::new(),
            body: Some(envelope::Body::Discovery(DiscoveryPayload {
                packet: packet.encode_to_vec(),
            })),
        };
        (packet.encoded_len(), envelope.encoded_len())
    }

    #[test]
    fn announcement_signature_binds_identity_and_contents() {
        let identity = Identity::generate();

        let mut device = nearby(&identity, DISCOVERY_A, 100);

        assert!(device.verify());

        device.display_name.push_str(" tampered");

        assert!(!device.verify());
    }

    #[test]
    fn a_new_discovery_id_replaces_the_same_device() {
        let identity = Identity::generate();
        let mut registry = DiscoveryRegistry::default();
        registry.announce(nearby(&identity, DISCOVERY_A, 200));
        registry.announce(nearby(&identity, DISCOVERY_B, 300));

        let visible = registry.visible(100);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].discovery_id, DISCOVERY_B);
    }

    #[test]
    fn invalid_key_package_response_does_not_consume_pending_request() {
        let requester = Identity::generate();
        let responder = Identity::generate();
        let device = nearby(&responder, DISCOVERY_A, 200);
        let request = request_key_package(&requester, device, 42, 100);
        let mut response = KeyPackageResponse {
            request_id: request.request_id.clone(),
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
    fn key_package_request_is_not_recreated_while_pending() {
        let requester = Identity::generate();
        let responder = Identity::generate();
        let device = nearby(&responder, "00000000-0000-0000-0000-000000000000", 700);
        let first = request_key_package(&requester, device.clone(), 77, 100);
        let second = request_key_package(&requester, device, 77, 101);
        assert_eq!(first.request_id, second.request_id);
    }

    #[test]
    fn recurring_announcement_envelope_stays_small() {
        use crate::felrax_discovery::DeviceAnnouncement;

        let identity = Identity::generate();
        let device = nearby(&identity, "00000000-0000-0000-0000-000000000000", 700);
        let (packet_size, envelope_size) =
            encoded_sizes(discovery_packet::Body::Announcement(DeviceAnnouncement {
                discovery_id: uuid_bytes(&device.discovery_id).unwrap(),
                display_name: device.display_name,
                signing_public_key: device.signing_public_key.to_vec(),
                encryption_public_key: device.encryption_public_key.to_vec(),
                capability_flags: capability_flags(&device.capabilities),
                expires_at: device.expires_at,
                signature: device.signature,
            }));

        println!(
            "discovery packet={} envelope={}",
            packet_size, envelope_size
        );
        assert!(packet_size <= 180);
        assert!(envelope_size <= 200);
    }

    #[test]
    fn fallback_presence_envelope_stays_radio_small() {
        let identity = Identity::generate();
        let mut presence = WireGroupPresence {
            group_ids: vec![42_u128.to_be_bytes().to_vec()],
            member_id: member_fingerprint(&identity.signing_public_key()).to_vec(),
            observed_at: 700,
            expires_at: 880,
            signature: Vec::new(),
        };
        presence.signature = identity
            .sign_bytes(&presence_signing_bytes(&presence))
            .to_vec();
        assert!(verify_group_presence(
            &presence,
            &identity.signing_public_key()
        ));
        let mut tampered = presence.clone();
        tampered.expires_at -= 1;
        assert!(!verify_group_presence(
            &tampered,
            &identity.signing_public_key()
        ));
        let (packet_size, envelope_size) =
            encoded_sizes(discovery_packet::Body::Presence(presence));

        println!(
            "fallback presence packet={} envelope={}",
            packet_size, envelope_size
        );
        assert!(packet_size <= 128);
        assert!(envelope_size <= 150);
    }

    #[test]
    fn presence_batches_are_sorted_deduplicated_and_radio_bounded() {
        let identity = Identity::generate();
        let group_ids = (1_u128..=100).rev().chain([42, 42]);
        let packets = group_presence_packets(&identity, group_ids, 1_787_432_849);

        assert_eq!(packets.len(), 7);
        let decoded = packets
            .iter()
            .flat_map(|presence| {
                assert!(verify_group_presence(
                    presence,
                    &identity.signing_public_key()
                ));
                let (_, envelope_size) =
                    encoded_sizes(discovery_packet::Body::Presence(presence.clone()));
                assert!(envelope_size <= 420);
                decode_presence_group_ids(presence).unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(decoded, (1_u128..=100).collect::<Vec<_>>());

        let batched_bytes = packets
            .into_iter()
            .map(|presence| encoded_sizes(discovery_packet::Body::Presence(presence)).1)
            .sum::<usize>();
        let individual_bytes = (1_u128..=100)
            .map(|group_id| {
                let presence = group_presence_packets(&identity, [group_id], 1_787_432_849)
                    .pop()
                    .unwrap();
                encoded_sizes(discovery_packet::Body::Presence(presence)).1
            })
            .sum::<usize>();
        assert!(batched_bytes * 3 < individual_bytes);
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
        assert!(request_sizes.1 <= 200);
        assert!(response_sizes.1 <= 480);
        assert!(take_key_package_response(&response, 101).is_some());
    }

    #[test]
    fn invite_signature_binds_welcome_and_group_metadata() {
        let identity = Identity::generate();
        let invited_identity = Identity::generate();

        let owner = GroupMember::from_identity(&identity, MemberRole::Owner);
        let mut invited = GroupMember::from_identity(&invited_identity, MemberRole::Member);
        invited.status = MemberStatus::Pending;
        invited.invite_id = Some(INVITE_A.to_owned());

        let mut invite = NearbyInviteRequest {
            request_id: "local-request".to_owned(),
            invite_id: INVITE_A.to_owned(),
            discovery_id: DISCOVERY_A.to_owned(),
            group_id: 42,
            welcome: vec![3, 4],
            group_name: "Alpha".to_owned(),
            owner_device_id: identity.device_id().to_owned(),
            members: BTreeMap::from([
                (owner.device_id.clone(), owner),
                (invited.device_id.clone(), invited),
            ]),
            sender_device_id: String::new(),
            sender_signing_public_key: [0; 32],
            target_signing_public_key: invited_identity.signing_public_key(),
            expires_at: time::now_ts().seconds.max(0) as u64 + 600,
            protocol: group::GroupProtocol::Mls,
            static_key_packages: Vec::new(),
            signature: Vec::new(),
        };

        invite.sign(&identity);

        assert!(invite.verify());
        let proto = invite.to_proto().unwrap();
        assert_eq!(proto.group_id, 42_u128.to_be_bytes());
        assert_eq!(proto.members.len(), 2);
        assert!(proto.members.iter().any(|member| member.role == 1));

        invite.request_id = "transport-generated-request".to_owned();

        assert!(invite.verify());

        let mut tampered = invite.clone();
        tampered.group_name = "Tampered".to_owned();
        assert!(!tampered.verify());

        let mut tampered = invite.clone();
        tampered
            .members
            .get_mut(identity.device_id())
            .unwrap()
            .display_name = "Forged callsign".to_owned();
        assert!(!tampered.verify());

        let mut tampered = invite;
        tampered.expires_at += 1;
        assert!(!tampered.verify());
    }

    #[test]
    fn invite_decision_is_small_and_binds_the_result() {
        let identity = Identity::generate();
        let mut decision = InviteDecision {
            invite_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
            group_id: 42_u128.to_be_bytes().to_vec(),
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
