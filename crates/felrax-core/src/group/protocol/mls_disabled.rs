use crate::profile::Identity;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::{Zeroize, ZeroizeOnDrop};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MlsCommitBundle {
    pub group_id: u128,
    pub epoch: u64,
    pub commit: Vec<u8>,
    pub welcomes: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MlsEpochState {
    pub group_id: u128,
    pub epoch: u64,
    pub removed: bool,
    pub committer_device_id: String,
    pub membership_changed: bool,
    pub member_device_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MlsApplicationMessage {
    pub sender_device_id: String,
    pub sender_public_key: [u8; 32],
    pub plaintext: Vec<u8>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MlsStorageData {
    group_states: BTreeMap<String, Vec<u8>>,
    epochs: BTreeMap<String, BTreeMap<u64, Vec<u8>>>,
    key_packages: BTreeMap<String, StoredKeyPackage>,
}

impl MlsStorageData {
    pub(crate) fn group_state_count(&self) -> usize {
        self.group_states.len()
    }

    pub(crate) fn epoch_blob_count(&self) -> usize {
        self.epochs.values().map(BTreeMap::len).sum()
    }
}

impl Zeroize for MlsStorageData {
    fn zeroize(&mut self) {
        for state in self.group_states.values_mut() {
            state.zeroize();
        }
        for epochs in self.epochs.values_mut() {
            for state in epochs.values_mut() {
                state.zeroize();
            }
        }
        for package in self.key_packages.values_mut() {
            package.zeroize();
        }
        self.group_states.clear();
        self.epochs.clear();
        self.key_packages.clear();
    }
}

impl ZeroizeOnDrop for MlsStorageData {}

impl Drop for MlsStorageData {
    fn drop(&mut self) {
        self.zeroize();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(rename_all = "camelCase")]
struct StoredKeyPackage {
    key_package_bytes: Vec<u8>,
    init_key: Vec<u8>,
    leaf_node_key: Vec<u8>,
    expiration: u64,
}

fn unavailable<T>() -> anyhow::Result<T> {
    anyhow::bail!("MLS support is not compiled in")
}

pub fn create_group(_identity: &mut Identity, _group_id: u128) -> anyhow::Result<u64> {
    unavailable()
}

pub fn generate_key_package(_identity: &mut Identity) -> anyhow::Result<Vec<u8>> {
    unavailable()
}

pub fn prepare_add_member(
    _identity: &mut Identity,
    _group_id: u128,
    _key_package: &[u8],
    _expected_device_id: &str,
) -> anyhow::Result<MlsCommitBundle> {
    unavailable()
}

pub fn prepare_remove_member(
    _identity: &mut Identity,
    _group_id: u128,
    _device_id: &str,
) -> anyhow::Result<MlsCommitBundle> {
    unavailable()
}

pub fn prepare_epoch_update(
    _identity: &mut Identity,
    _group_id: u128,
) -> anyhow::Result<MlsCommitBundle> {
    unavailable()
}

pub fn apply_commit<F>(
    _identity: &mut Identity,
    _group_id: u128,
    _commit: &[u8],
    _can_manage_members: F,
) -> anyhow::Result<MlsEpochState>
where
    F: FnOnce(&str) -> bool,
{
    unavailable()
}

pub fn apply_pending_commit(
    _identity: &mut Identity,
    _group_id: u128,
) -> anyhow::Result<MlsEpochState> {
    unavailable()
}

pub fn join_group(_identity: &mut Identity, _welcome: &[u8]) -> anyhow::Result<MlsEpochState> {
    unavailable()
}

pub fn encrypt_application_message(
    _identity: &mut Identity,
    _group_id: u128,
    _plaintext: &[u8],
) -> anyhow::Result<Vec<u8>> {
    unavailable()
}

pub fn encrypt_application_messages(
    _identity: &mut Identity,
    _messages: &[(u128, Vec<u8>)],
) -> anyhow::Result<Vec<anyhow::Result<Vec<u8>>>> {
    unavailable()
}

pub fn process_application_message(
    _identity: &mut Identity,
    _group_id: u128,
    _message: &[u8],
) -> anyhow::Result<MlsApplicationMessage> {
    unavailable()
}

pub fn message_group_id(_message: &[u8]) -> anyhow::Result<u128> {
    unavailable()
}

pub fn message_epoch(_message: &[u8]) -> anyhow::Result<Option<u64>> {
    unavailable()
}
