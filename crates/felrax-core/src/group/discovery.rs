use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
use parking_lot::Mutex;
use prost::Message;
use serde::{Deserialize, Serialize};

use crate::{
    felrax_discovery::{
        DiscoveryGroupMember, DiscoveryPacket, KeyPackageRequest, KeyPackageResponse, NearbyInvite,
        discovery_packet,
    },
    felrax_message::{DiscoveryPayload, Envelope, Version, envelope},
    group::{self, GroupId, GroupMember},
    profile::{Identity, ProfileStoreHandle, uid_for_public_key},
};

const KEY_PACKAGE_REQUEST_TTL_SECONDS: u64 = 60;
const KEY_PACKAGE_RETRY_DELAYS_SECONDS: [u64; 3] = [5, 15, 30];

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
        if self.sender_device_id != uid_for_public_key(&self.sender_signing_public_key) {
            return false;
        }

        let Some(sender) = self.members.get(&self.sender_device_id) else {
            return false;
        };

        if !sender.role.can_manage_members()
            || sender.status != crate::group::MemberStatus::Active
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
            role: crate::group::MemberRole,
            joined_at: u64,
        }

        #[derive(Serialize)]
        struct SignedInvite<'a> {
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
                        crate::group::MemberRole::Owner => 1,
                        crate::group::MemberRole::Admin => 2,
                        crate::group::MemberRole::Member => 3,
                        crate::group::MemberRole::Observer => 4,
                    },
                    joined_at: member.joined_at,
                })
                .collect(),
            sender_device_id: self.sender_device_id.clone(),
            sender_signing_public_key: self.sender_signing_public_key.to_vec(),
            signature: self.signature.clone(),
        }
    }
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

pub fn publish_packet(body: discovery_packet::Body) {
    let packet = DiscoveryPacket {
        version: 1,
        packet_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
        body: Some(body),
    };
    crate::network::publish(Envelope {
        version: Version::Version1 as i32,
        transport_uid: uuid::Uuid::new_v4().as_bytes().to_vec(),
        group_id: vec![0; 16],
        body: Some(envelope::Body::Discovery(DiscoveryPayload {
            packet: packet.encode_to_vec(),
        })),
    });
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

pub fn invite_workflow_pending(discovery_id: &str, group_id: GroupId) -> bool {
    let now = crate::time::now_ts().seconds.max(0) as u64;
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

    for request in &ready {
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
        log::info!(
            "Staging inbound MLS invite group={} name=\"{}\" sender={}",
            group::display_group_id(request.group_id),
            request.group_name,
            request.sender_device_id
        );

        INBOUND_INVITES.lock().push(request);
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

/// Accepts a previously staged discovery invite.
///
/// This consumes the invite, joins the MLS group using the Welcome contained
/// inside the invite, creates the corresponding local Felrax group, enables
/// send/receive, and restores the member metadata carried by the invite.
pub fn accept_inbound_invite(
    profile_store: &ProfileStoreHandle,
    request_id: &str,
) -> anyhow::Result<u128> {
    let request = take_inbound_invite(request_id)
        .ok_or_else(|| anyhow::anyhow!("inbound invite not found: {request_id}"))?;

    let group_id = request.group_id;

    log::info!(
        "Accepting inbound MLS invite group={} name=\"{}\" request={}",
        group::display_group_id(group_id),
        request.group_name,
        request_id
    );

    let result = profile_store.edit(|profile| -> anyhow::Result<u64> {
        let state = group::mls::join_group(&mut profile.identity, &request.welcome)?;

        if state.group_id != group_id {
            anyhow::bail!(
                "MLS Welcome group ID mismatch: expected {}, got {}",
                group::display_group_id(group_id),
                group::display_group_id(state.group_id)
            );
        }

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

        Ok(state.epoch)
    });

    match result {
        Ok(epoch) => {
            log::info!(
                "Accepted inbound MLS invite group={} epoch={}",
                group::display_group_id(group_id),
                epoch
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

        let owner = GroupMember::from_identity(&identity, crate::group::MemberRole::Owner);

        let mut invite = NearbyInviteRequest {
            request_id: "local-request".to_owned(),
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
}
