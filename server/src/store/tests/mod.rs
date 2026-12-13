mod history;
mod retained_state;

use super::{Envelope, FetchPage, FetchRequest, MessageStore, envelope};
use felrax_network_engine::proto::message::{StaticGroupPayload, Version};

pub(super) fn state_envelope(uid: u8, key: &[u8], version: u64, expires_at: u64) -> Envelope {
    Envelope {
        version: Version::Version1.into(),
        transport_uid: vec![uid],
        group_id: vec![7; 16],
        body: Some(envelope::Body::StaticGroup(StaticGroupPayload {
            sender_device_id: vec![1; 16],
            state_key: key.to_vec(),
            sequence: version,
            expires_at,
            state_metadata_signed: !key.is_empty(),
            ..StaticGroupPayload::default()
        })),
    }
}

pub(super) fn state_envelope_from(
    sender: u8,
    uid: u8,
    key: &[u8],
    version: u64,
    tombstone: bool,
) -> Envelope {
    let mut envelope = state_envelope(uid, key, version, 0);
    if let Some(envelope::Body::StaticGroup(payload)) = envelope.body.as_mut() {
        payload.sender_device_id = vec![sender; 16];
        payload.state_tombstone = tombstone;
    }
    envelope
}

pub(super) fn snapshot(store: &mut MessageStore) -> FetchPage {
    store
        .fetch(FetchRequest {
            current_state_only: true,
            sender_scoped_state: true,
            limit: 100,
            max_bytes: 1024 * 1024,
            ..FetchRequest::default()
        })
        .unwrap()
}

pub(super) fn uids(page: &FetchPage) -> Vec<Vec<u8>> {
    page.items
        .iter()
        .map(|item| item.envelope.as_ref().unwrap().transport_uid.clone())
        .collect()
}

pub(super) fn all(store: &mut MessageStore) -> FetchPage {
    store
        .fetch(FetchRequest {
            limit: 100,
            max_bytes: 1024 * 1024,
            ..FetchRequest::default()
        })
        .unwrap()
}
