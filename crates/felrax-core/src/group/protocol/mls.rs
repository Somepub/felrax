use crate::profile::{Identity, uid_for_public_key};
use mls_rs::{
    CipherSuite, Client, GroupStateStorage, KeyPackageStorage, MlsMessage,
    client_builder::MlsConfig,
    identity::{
        SigningIdentity,
        basic::{BasicCredential, BasicIdentityProvider},
    },
    time::MlsTime,
};
use mls_rs_core::{
    crypto::HpkeSecretKey,
    group::{EpochRecord, GroupState},
    key_package::KeyPackageData,
};
use mls_rs_crypto_rustcrypto::RustCryptoProvider;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, convert::Infallible, sync::Arc};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const CIPHER_SUITE: CipherSuite = CipherSuite::CURVE25519_AES128;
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

#[derive(Debug, Clone)]
pub struct MlsStorage {
    inner: Arc<Mutex<MlsStorageData>>,
}

impl MlsStorage {
    pub fn new(data: MlsStorageData) -> Self {
        Self {
            inner: Arc::new(Mutex::new(data)),
        }
    }

    fn into_data(self) -> MlsStorageData {
        match Arc::try_unwrap(self.inner) {
            Ok(inner) => inner.into_inner(),
            Err(inner) => inner.lock().clone(),
        }
    }
}

fn with_storage<T>(
    identity: &mut Identity,
    operation: impl FnOnce(&Identity, MlsStorage) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let storage = MlsStorage::new(std::mem::take(&mut identity.mls_storage));
    let result = operation(identity, storage.clone());
    identity.mls_storage = storage.into_data();
    result
}

impl GroupStateStorage for MlsStorage {
    type Error = Infallible;

    fn state(&self, group_id: &[u8]) -> Result<Option<Zeroizing<Vec<u8>>>, Self::Error> {
        Ok(self
            .inner
            .lock()
            .group_states
            .get(&storage_id(group_id))
            .cloned()
            .map(Zeroizing::new))
    }

    fn epoch(
        &self,
        group_id: &[u8],
        epoch_id: u64,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, Self::Error> {
        Ok(self
            .inner
            .lock()
            .epochs
            .get(&storage_id(group_id))
            .and_then(|epochs| epochs.get(&epoch_id))
            .cloned()
            .map(Zeroizing::new))
    }

    fn write(
        &mut self,
        state: GroupState,
        epoch_inserts: Vec<EpochRecord>,
        epoch_updates: Vec<EpochRecord>,
    ) -> Result<(), Self::Error> {
        let id = storage_id(&state.id);
        let state_bytes = state.data.to_vec();
        let epoch_bytes = epoch_inserts
            .into_iter()
            .chain(epoch_updates)
            .map(|epoch| (epoch.id, epoch.data.to_vec()))
            .collect::<Vec<_>>();
        let mut storage = self.inner.lock();
        storage.group_states.insert(id.clone(), state_bytes);
        let epochs = storage.epochs.entry(id).or_default();
        for (epoch_id, epoch_bytes) in epoch_bytes {
            epochs.insert(epoch_id, epoch_bytes);
        }
        while epochs.len() > 32 {
            let Some(oldest) = epochs.keys().next().copied() else {
                break;
            };
            epochs.remove(&oldest);
        }
        Ok(())
    }

    fn max_epoch_id(&self, group_id: &[u8]) -> Result<Option<u64>, Self::Error> {
        Ok(self
            .inner
            .lock()
            .epochs
            .get(&storage_id(group_id))
            .and_then(|epochs| epochs.keys().next_back().copied()))
    }
}

impl KeyPackageStorage for MlsStorage {
    type Error = Infallible;

    fn delete(&mut self, id: &[u8]) -> Result<(), Self::Error> {
        self.inner.lock().key_packages.remove(&storage_id(id));
        Ok(())
    }

    fn insert(&mut self, id: Vec<u8>, package: KeyPackageData) -> Result<(), Self::Error> {
        self.inner.lock().key_packages.insert(
            storage_id(&id),
            StoredKeyPackage {
                key_package_bytes: package.key_package_bytes,
                init_key: package.init_key.as_ref().to_vec(),
                leaf_node_key: package.leaf_node_key.as_ref().to_vec(),
                expiration: package.expiration,
            },
        );
        Ok(())
    }

    fn get(&self, id: &[u8]) -> Result<Option<KeyPackageData>, Self::Error> {
        Ok(self
            .inner
            .lock()
            .key_packages
            .get(&storage_id(id))
            .cloned()
            .map(|package| {
                KeyPackageData::new(
                    package.key_package_bytes.clone(),
                    HpkeSecretKey::from(package.init_key.clone()),
                    HpkeSecretKey::from(package.leaf_node_key.clone()),
                    package.expiration,
                )
            }))
    }
}

pub fn create_group(identity: &mut Identity, group_id: u128) -> anyhow::Result<u64> {
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let mut group = client
            .group_builder()?
            .with_group_id(group_id.to_be_bytes().to_vec())
            .build()?;
        group.write_to_storage()?;
        Ok(group.current_epoch())
    })
}

pub fn generate_key_package(identity: &mut Identity) -> anyhow::Result<Vec<u8>> {
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let now = MlsTime::now().seconds_since_epoch();
        let not_before = MlsTime::from(now.saturating_sub(60));
        let key_package = client.generate_key_package_message(
            Default::default(),
            Default::default(),
            Some(not_before),
        )?;
        Ok(key_package.to_bytes()?)
    })
}

pub fn prepare_add_member(
    identity: &mut Identity,
    group_id: u128,
    key_package: &[u8],
    expected_device_id: &str,
) -> anyhow::Result<MlsCommitBundle> {
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let mut group = client.load_group(&group_id.to_be_bytes())?;
        let key_package = MlsMessage::from_bytes(key_package)?;
        let key_package_public_key = key_package
            .as_key_package()
            .and_then(|package| package.signing_identity().credential.as_basic())
            .and_then(|credential| credential.identifier.as_slice().try_into().ok())
            .ok_or_else(|| anyhow::anyhow!("MLS KeyPackage has an invalid device identity"))?;
        let key_package_device_id = uid_for_public_key(&key_package_public_key);
        anyhow::ensure!(
            key_package_device_id == expected_device_id,
            "MLS KeyPackage identity does not match the signed discovery device"
        );
        let output = group.commit_builder().add_member(key_package)?.build()?;
        let bundle = commit_bundle(group_id, group.current_epoch(), &output)?;
        group.write_to_storage()?;
        Ok(bundle)
    })
}

pub fn prepare_remove_member(
    identity: &mut Identity,
    group_id: u128,
    device_id: &str,
) -> anyhow::Result<MlsCommitBundle> {
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let mut group = client.load_group(&group_id.to_be_bytes())?;
        let member = group
            .roster()
            .members()
            .into_iter()
            .find(|member| {
                device_id_from_signing_identity(&member.signing_identity).as_deref()
                    == Some(device_id)
            })
            .ok_or_else(|| anyhow::anyhow!("MLS member {device_id} was not found"))?;
        let output = group
            .commit_builder()
            .remove_member(member.index)?
            .build()?;
        let bundle = commit_bundle(group_id, group.current_epoch(), &output)?;
        group.write_to_storage()?;
        Ok(bundle)
    })
}

pub fn prepare_epoch_update(
    identity: &mut Identity,
    group_id: u128,
) -> anyhow::Result<MlsCommitBundle> {
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let mut group = client.load_group(&group_id.to_be_bytes())?;
        let output = group.commit_builder().build()?;
        let bundle = commit_bundle(group_id, group.current_epoch(), &output)?;
        group.write_to_storage()?;
        Ok(bundle)
    })
}

pub fn apply_commit<F>(
    identity: &mut Identity,
    group_id: u128,
    commit: &[u8],
    can_manage_members: F,
) -> anyhow::Result<MlsEpochState>
where
    F: FnOnce(&str) -> bool,
{
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let mut group = client.load_group(&group_id.to_be_bytes())?;
        let prior_member_device_ids = roster_device_ids(&group);
        let prior_members = group.roster().members();
        let received = group.process_incoming_message(MlsMessage::from_bytes(commit)?)?;
        let mls_rs::group::ReceivedMessage::Commit(description) = received else {
            anyhow::bail!("MLS payload is not a commit");
        };
        let committer = prior_members
            .iter()
            .find(|member| member.index == description.committer)
            .ok_or_else(|| anyhow::anyhow!("MLS committer is not in the prior group roster"))?;
        let committer_device_id = device_id_from_signing_identity(&committer.signing_identity)
            .ok_or_else(|| anyhow::anyhow!("MLS committer has an invalid device identity"))?;
        let removed = matches!(
            description.effect,
            mls_rs::group::CommitEffect::Removed { .. }
        );
        let member_device_ids = roster_device_ids(&group);
        let membership_changed = removed || prior_member_device_ids != member_device_ids;
        anyhow::ensure!(
            !description.is_external,
            "external MLS commits are not enabled for Felrax groups"
        );
        anyhow::ensure!(
            !membership_changed || can_manage_members(&committer_device_id),
            "device {committer_device_id} is not authorized to change group membership"
        );
        group.write_to_storage()?;
        Ok(MlsEpochState {
            group_id,
            epoch: group.current_epoch(),
            removed,
            committer_device_id,
            membership_changed,
            member_device_ids,
        })
    })
}

pub fn apply_pending_commit(
    identity: &mut Identity,
    group_id: u128,
) -> anyhow::Result<MlsEpochState> {
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let mut group = client.load_group(&group_id.to_be_bytes())?;
        let prior_member_device_ids = roster_device_ids(&group);
        let description = group.apply_pending_commit()?;
        let removed = matches!(
            description.effect,
            mls_rs::group::CommitEffect::Removed { .. }
        );
        let member_device_ids = roster_device_ids(&group);
        let membership_changed = removed || prior_member_device_ids != member_device_ids;
        group.write_to_storage()?;
        Ok(MlsEpochState {
            group_id,
            epoch: group.current_epoch(),
            removed,
            committer_device_id: identity.device_id().to_owned(),
            membership_changed,
            member_device_ids,
        })
    })
}

pub fn join_group(identity: &mut Identity, welcome: &[u8]) -> anyhow::Result<MlsEpochState> {
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let welcome = MlsMessage::from_bytes(welcome)?;
        let (mut group, _) = client.join_group(None, &welcome, None)?;
        group.write_to_storage()?;
        Ok(MlsEpochState {
            group_id: group_id_from_bytes(group.group_id())?,
            epoch: group.current_epoch(),
            removed: false,
            committer_device_id: identity.device_id().to_owned(),
            membership_changed: true,
            member_device_ids: roster_device_ids(&group),
        })
    })
}

fn roster_device_ids<C: MlsConfig>(group: &mls_rs::Group<C>) -> Vec<String> {
    group
        .roster()
        .members_iter()
        .filter_map(|member| device_id_from_signing_identity(&member.signing_identity))
        .collect()
}

pub fn encrypt_application_message(
    identity: &mut Identity,
    group_id: u128,
    plaintext: &[u8],
) -> anyhow::Result<Vec<u8>> {
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let mut group = client.load_group(&group_id.to_be_bytes())?;
        let message = group.encrypt_application_message(plaintext, Default::default())?;
        group.write_to_storage()?;
        Ok(message.to_bytes()?)
    })
}

pub fn encrypt_application_messages(
    identity: &mut Identity,
    messages: &[(u128, Vec<u8>)],
) -> anyhow::Result<Vec<anyhow::Result<Vec<u8>>>> {
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let mut encrypted = Vec::with_capacity(messages.len());
        for (group_id, plaintext) in messages {
            let result = (|| {
                let mut group = client.load_group(&group_id.to_be_bytes())?;
                let message = group.encrypt_application_message(plaintext, Default::default())?;
                group.write_to_storage()?;
                Ok(message.to_bytes()?)
            })();
            encrypted.push(result);
        }
        Ok(encrypted)
    })
}

pub fn process_application_message(
    identity: &mut Identity,
    group_id: u128,
    message: &[u8],
) -> anyhow::Result<MlsApplicationMessage> {
    with_storage(identity, |identity, storage| {
        let client = client(identity, storage)?;
        let mut group = client.load_group(&group_id.to_be_bytes())?;
        let members = group.roster().members();
        let received = group.process_incoming_message(MlsMessage::from_bytes(message)?)?;
        let mls_rs::group::ReceivedMessage::ApplicationMessage(application) = received else {
            anyhow::bail!("MLS message does not contain application data");
        };
        let sender = members
            .iter()
            .find(|member| member.index == application.sender_index)
            .ok_or_else(|| anyhow::anyhow!("MLS application sender is not in the group roster"))?;
        let sender_public_key = signing_public_key(&sender.signing_identity).ok_or_else(|| {
            anyhow::anyhow!("MLS application sender has an invalid device identity")
        })?;
        let sender_device_id = uid_for_public_key(&sender_public_key);
        let plaintext = application.data().to_vec();
        group.write_to_storage()?;
        Ok(MlsApplicationMessage {
            sender_device_id,
            sender_public_key,
            plaintext,
        })
    })
}

fn commit_bundle(
    group_id: u128,
    current_epoch: u64,
    output: &mls_rs::group::CommitOutput,
) -> anyhow::Result<MlsCommitBundle> {
    Ok(MlsCommitBundle {
        group_id,
        epoch: current_epoch.saturating_add(1),
        commit: output.commit_message.to_bytes()?,
        welcomes: output
            .welcome_messages
            .iter()
            .map(MlsMessage::to_bytes)
            .collect::<Result<Vec<_>, _>>()?,
    })
}

fn group_id_from_bytes(bytes: &[u8]) -> anyhow::Result<u128> {
    let bytes: [u8; 16] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid MLS Group ID"))?;
    Ok(u128::from_be_bytes(bytes))
}

pub fn message_group_id(message: &[u8]) -> anyhow::Result<u128> {
    let message = MlsMessage::from_bytes(message)?;
    let group_id = message
        .group_id()
        .ok_or_else(|| anyhow::anyhow!("MLS message does not expose a Group ID"))?;
    group_id_from_bytes(group_id)
}

pub fn message_epoch(message: &[u8]) -> anyhow::Result<Option<u64>> {
    Ok(MlsMessage::from_bytes(message)?.epoch())
}

fn client(
    identity: &Identity,
    storage: MlsStorage,
) -> anyhow::Result<Client<impl MlsConfig + use<>>> {
    let provider = RustCryptoProvider::default();
    let public = identity.signing_public_key().to_vec().into();
    let secret = identity.signing_key().to_keypair_bytes().to_vec().into();
    let credential = BasicCredential::new(identity.signing_public_key().to_vec());
    let signing_identity = SigningIdentity::new(credential.into_credential(), public);

    Ok(Client::builder()
        .identity_provider(BasicIdentityProvider)
        .crypto_provider(provider)
        .key_package_repo(storage.clone())
        .group_state_storage(storage)
        .signing_identity(signing_identity, secret, CIPHER_SUITE)
        .build())
}

fn signing_public_key(signing_identity: &SigningIdentity) -> Option<[u8; 32]> {
    signing_identity
        .credential
        .as_basic()
        .and_then(|credential| credential.identifier.as_slice().try_into().ok())
}

fn device_id_from_signing_identity(signing_identity: &SigningIdentity) -> Option<String> {
    signing_public_key(signing_identity).map(|key| uid_for_public_key(&key))
}

fn storage_id(bytes: &[u8]) -> String {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    URL_SAFE_NO_PAD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        envelope::EnvelopeBuilder,
        felrax_message::{Dot, MlsMessageKind, feature::Geom},
        platform::gps::GpsLocation,
    };
    use prost::Message as _;

    #[test]
    fn creates_persistent_group_state_and_key_package_secrets() {
        let mut identity = Identity::generate();
        let epoch = create_group(&mut identity, 42).unwrap();
        assert_eq!(epoch, 0);
        assert!(!identity.mls_storage.group_states.is_empty());

        let package = generate_key_package(&mut identity).unwrap();
        assert!(!package.is_empty());
        assert!(!identity.mls_storage.key_packages.is_empty());
    }

    #[test]
    fn offline_member_processes_ordered_commits_and_removed_member_loses_access() {
        let group_id = 42;
        let mut alice = Identity::generate();
        let mut bob = Identity::generate();
        create_group(&mut alice, group_id).unwrap();

        let bob_package = generate_key_package(&mut bob).unwrap();
        assert!(prepare_add_member(&mut alice, group_id, &bob_package, "wrong-device").is_err());
        let add = prepare_add_member(&mut alice, group_id, &bob_package, bob.device_id()).unwrap();
        let alice_added = apply_pending_commit(&mut alice, group_id).unwrap();
        let bob_joined = join_group(&mut bob, &add.welcomes[0]).unwrap();
        assert_eq!(alice_added.epoch, bob_joined.epoch);

        let update = prepare_epoch_update(&mut alice, group_id).unwrap();
        let alice_updated = apply_pending_commit(&mut alice, group_id).unwrap();
        let bob_updated = apply_commit(&mut bob, group_id, &update.commit, |_| true).unwrap();
        assert_eq!(alice_updated.epoch, bob_updated.epoch);
        assert!(!alice_updated.membership_changed);

        let mut unauthorized_bob = bob.clone();
        let unauthorized_removal =
            prepare_remove_member(&mut unauthorized_bob, group_id, alice.device_id()).unwrap();
        let rejected = apply_commit(&mut alice, group_id, &unauthorized_removal.commit, |_| {
            false
        });
        assert!(rejected.is_err());

        let encrypted = encrypt_application_message(&mut alice, group_id, b"hello").unwrap();
        assert_eq!(
            process_application_message(&mut bob, group_id, &encrypted)
                .unwrap()
                .plaintext,
            b"hello"
        );

        let removal = prepare_remove_member(&mut alice, group_id, bob.device_id()).unwrap();
        let alice_after_removal = apply_pending_commit(&mut alice, group_id).unwrap();
        let bob_after_removal =
            apply_commit(&mut bob, group_id, &removal.commit, |_| true).unwrap();
        assert!(!alice_after_removal.removed);
        assert!(bob_after_removal.removed);
        assert!(alice_after_removal.membership_changed);
        assert_eq!(alice_after_removal.committer_device_id, alice.device_id());

        let encrypted = encrypt_application_message(&mut alice, group_id, b"after").unwrap();
        assert!(process_application_message(&mut bob, group_id, &encrypted).is_err());
    }

    #[test]
    fn committer_advances_locally_without_a_transport_echo() {
        let group_id = 84;
        let mut owner = Identity::generate();
        let mut invited = Identity::generate();
        create_group(&mut owner, group_id).unwrap();

        let key_package = generate_key_package(&mut invited).unwrap();
        let add =
            prepare_add_member(&mut owner, group_id, &key_package, invited.device_id()).unwrap();
        let owner_state = apply_pending_commit(&mut owner, group_id).unwrap();
        let invited_state = join_group(&mut invited, &add.welcomes[0]).unwrap();

        assert_eq!(owner_state.epoch, add.epoch);
        assert_eq!(owner_state.epoch, invited_state.epoch);
        assert!(
            owner_state
                .member_device_ids
                .iter()
                .any(|device_id| device_id == invited.device_id())
        );

        let encrypted = encrypt_application_message(&mut owner, group_id, b"after-invite").unwrap();
        assert_eq!(
            process_application_message(&mut invited, group_id, &encrypted)
                .unwrap()
                .plaintext,
            b"after-invite"
        );
    }

    #[test]
    fn radio_hot_path_messages_stay_within_packet_budget() {
        const RADIO_PACKET_BUDGET: usize = 256;
        let group_id = 42;
        let mut identity = Identity::generate();
        create_group(&mut identity, group_id).unwrap();

        let commands = [
            (
                "move",
                EnvelopeBuilder::move_feature_command(
                    &identity, group_id, 1, "abc12345", 59.437, 24.7536,
                ),
            ),
            (
                "remove",
                EnvelopeBuilder::remove_features_command(
                    &identity,
                    group_id,
                    2,
                    (0..3).map(|index| format!("obj{index:08}")).collect(),
                ),
            ),
            (
                "pli",
                EnvelopeBuilder::pli_command(
                    &identity,
                    group_id,
                    3,
                    &GpsLocation {
                        latitude: 59.437,
                        longitude: 24.7536,
                        timestamp: 1_787_000_000,
                        ..Default::default()
                    },
                ),
            ),
            (
                "dot",
                EnvelopeBuilder::add_feature_command(
                    &identity,
                    group_id,
                    4,
                    EnvelopeBuilder::feature_build((59.437, 24.7536), Geom::Dot(Dot {}), None),
                ),
            ),
        ];

        for (name, content) in commands {
            let plaintext = content.encode_to_vec();
            let encrypted =
                encrypt_application_message(&mut identity, group_id, &plaintext).unwrap();
            let envelope =
                EnvelopeBuilder::mls(group_id, MlsMessageKind::MlsApplication, 0, encrypted);
            let size = envelope.encoded_len();
            log::debug!("radio packet {name}: {size} bytes");
            assert!(
                size <= RADIO_PACKET_BUDGET,
                "{name} envelope is {size} bytes (budget {RADIO_PACKET_BUDGET})",
            );
        }
    }
}
