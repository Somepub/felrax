use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::{
    group::{self, GroupMember},
    profile::{Identity, ProfileStoreHandle, uid_for_public_key},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NearbyDevice {
    pub discovery_id: String,
    pub device_id: String,
    pub display_name: String,
    pub signing_public_key: [u8; 32],
    pub encryption_public_key: [u8; 32],
    pub capabilities: Vec<String>,
    pub mls_key_package: Vec<u8>,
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

        key.verify(
            &self.signing_bytes(),
            &Signature::from_bytes(&signature),
        )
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

        key.verify(
            &self.signing_bytes(),
            &Signature::from_bytes(&signature),
        )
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
}

#[derive(Debug, Default)]
pub struct DiscoveryRegistry {
    devices: BTreeMap<String, NearbyDevice>,
}

static NEARBY_DEVICES: LazyLock<Mutex<DiscoveryRegistry>> =
    LazyLock::new(|| Mutex::new(DiscoveryRegistry::default()));

static INVITE_REQUESTS: LazyLock<Mutex<Vec<NearbyInviteRequest>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

static PENDING_INVITE_REQUESTS: LazyLock<Mutex<Vec<NearbyInviteRequest>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

static INBOUND_INVITES: LazyLock<Mutex<Vec<NearbyInviteRequest>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

static LOCAL_DISCOVERY_IDS: LazyLock<Mutex<BTreeSet<String>>> =
    LazyLock::new(|| Mutex::new(BTreeSet::new()));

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

    INVITE_REQUESTS.lock().extend(ready.iter().cloned());

    ready
}

pub fn discard_pending_invites(group_id: u128) {
    PENDING_INVITE_REQUESTS
        .lock()
        .retain(|request| request.group_id != group_id);
}

pub(crate) fn drain_invite_requests() -> Vec<NearbyInviteRequest> {
    std::mem::take(&mut *INVITE_REQUESTS.lock())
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
        let state = group::mls::join_group(
            &mut profile.identity,
            &request.welcome,
        )?;

        if state.group_id != group_id {
            anyhow::bail!(
                "MLS Welcome group ID mismatch: expected {}, got {}",
                group::display_group_id(group_id),
                group::display_group_id(state.group_id)
            );
        }

        let local_group_id = profile.groups.add_with_id(
            group_id,
            request.group_name.clone(),
            &profile.identity,
        );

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

    #[test]
    fn announcement_signature_binds_identity_and_contents() {
        let identity = Identity::generate();

        let mut device = NearbyDevice {
            discovery_id: "rotating-id".to_owned(),
            device_id: identity.device_id().to_owned(),
            display_name: identity.callsign.clone(),
            signing_public_key: [0; 32],
            encryption_public_key: [0; 32],
            capabilities: vec!["network".to_owned()],
            mls_key_package: vec![1, 2, 3],
            expires_at: 100,
            signature: Vec::new(),
        };

        device.sign(&identity);

        assert!(device.verify());

        device.display_name.push_str(" tampered");

        assert!(!device.verify());
    }

    #[test]
    fn invite_signature_binds_welcome_and_group_metadata() {
        let identity = Identity::generate();

        let owner = GroupMember::from_identity(
            &identity,
            crate::group::MemberRole::Owner,
        );

        let mut invite = NearbyInviteRequest {
            request_id: "local-request".to_owned(),
            discovery_id: "recipient".to_owned(),
            group_id: 42,
            commit: vec![1, 2],
            welcome: vec![3, 4],
            group_name: "Alpha".to_owned(),
            owner_device_id: identity.device_id().to_owned(),
            members: BTreeMap::from([
                (owner.device_id.clone(), owner),
            ]),
            sender_device_id: String::new(),
            sender_signing_public_key: [0; 32],
            signature: Vec::new(),
        };

        invite.sign(&identity);

        assert!(invite.verify());

        invite.request_id = "transport-generated-request".to_owned();

        assert!(invite.verify());

        invite.group_name = "Tampered".to_owned();

        assert!(!invite.verify());
    }
}
