use super::super::MessageStore;
use super::{all, state_envelope, uids};
use crate::subscriptions::SubscriptionAccess;
use felrax_network_engine::proto::{
    discovery::{DiscoveryPacket, discovery_packet},
    message::{Envelope, FetchRequest, envelope},
};
use prost::Message as _;
use rusqlite::Connection;
use std::{collections::HashSet, fs, path::Path, time::Instant};

#[test]
fn cursor_identity_resets_existing_client_once_and_survives_restart() {
    let path = std::env::temp_dir().join(format!(
        "felrax-cursor-epoch-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let mut old_store = MessageStore::open(&path).unwrap();
    assert!(
        old_store
            .add(&state_envelope(1, b"feature", 1, 0), 1)
            .unwrap()
    );
    drop(old_store);

    let connection = Connection::open(&path).unwrap();
    connection
        .execute(
            "UPDATE metadata SET value='existing-store' WHERE key='store_id'",
            [],
        )
        .unwrap();
    connection
        .execute("DELETE FROM metadata WHERE key='history_cursor_epoch'", [])
        .unwrap();
    drop(connection);

    let upgraded_store = MessageStore::open(&path).unwrap();
    let upgraded_page = upgraded_store.fetch(FetchRequest::default()).unwrap();
    let first_id = upgraded_page.store_id;
    assert_eq!(upgraded_page.items.len(), 1);
    drop(upgraded_store);

    let reopened_id = MessageStore::open(&path)
        .unwrap()
        .fetch(FetchRequest::default())
        .unwrap()
        .store_id;

    assert_ne!(first_id, "existing-store");
    assert_eq!(reopened_id, first_id);
    let _ = fs::remove_file(path);
}

#[test]
fn state_slot_keeps_only_the_latest_version() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    assert!(store.add(&state_envelope(1, b"feature", 1, 0), 1).unwrap());
    assert!(store.add(&state_envelope(2, b"feature", 2, 0), 2).unwrap());
    assert!(!store.add(&state_envelope(3, b"feature", 1, 0), 3).unwrap());
    let page = all(&mut store);
    assert_eq!(page.message_count, 1);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].envelope.as_ref().unwrap().transport_uid, [2]);
}

#[test]
fn a_page_can_skip_the_history_count() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    store.add(&state_envelope(1, b"", 0, 0), 1).unwrap();

    let page = store
        .fetch(FetchRequest {
            skip_message_count: true,
            limit: 100,
            max_bytes: 4096,
            ..FetchRequest::default()
        })
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.message_count, 0);
}

#[test]
fn a_read_connection_sees_what_the_writer_stored() {
    let directory = std::env::temp_dir().join(format!("felrax-reader-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&directory).unwrap();
    let mut store = MessageStore::open(&directory.join("messages.sqlite3")).unwrap();
    let reader = store.open_reader().unwrap().unwrap();
    store.add(&state_envelope(1, b"", 0, 0), 1).unwrap();
    store.add(&state_envelope(2, b"feature", 1, 0), 2).unwrap();

    let page = reader
        .fetch(FetchRequest {
            limit: 100,
            max_bytes: 4096,
            ..FetchRequest::default()
        })
        .unwrap();
    assert_eq!(uids(&page), vec![vec![1], vec![2]]);
    drop(reader);
    drop(store);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn an_in_memory_store_has_no_separate_read_connection() {
    let store = MessageStore::open(Path::new(":memory:")).unwrap();
    assert!(store.open_reader().unwrap().is_none());
}

#[test]
fn expired_state_is_not_returned() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    assert!(store.add(&state_envelope(1, b"pli", 1, 1), 1).unwrap());
    let page = all(&mut store);
    assert_eq!(page.message_count, 0);
    assert!(page.items.is_empty());
}

#[test]
fn retention_preserves_current_state() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    assert!(store.add(&state_envelope(1, b"feature", 1, 0), 1).unwrap());
    let removed = store.compact(1, 0, 0, 200_000).unwrap();
    assert_eq!(removed, 0);
    assert_eq!(all(&mut store).message_count, 1);
}

#[test]
fn authorized_fetch_excludes_unsubscribed_groups() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    let mut first = state_envelope(1, b"first", 1, 0);
    first.group_id = vec![1; 16];
    let mut second = state_envelope(2, b"second", 1, 0);
    second.group_id = vec![2; 16];
    assert!(store.add(&first, 1).unwrap());
    assert!(store.add(&second, 1).unwrap());
    let access = SubscriptionAccess {
        groups: HashSet::from([vec![1; 16]]),
        ..SubscriptionAccess::default()
    };
    let page = store
        .fetch_authorized(FetchRequest::default(), &access)
        .unwrap();
    assert_eq!(page.message_count, 1);
    assert_eq!(page.items.len(), 1);
    assert_eq!(
        page.items[0].envelope.as_ref().unwrap().group_id,
        vec![1; 16]
    );
}

#[test]
fn authorized_group_ids_are_bound_values() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    let malicious_group = b"' OR 1=1; DROP TABLE envelopes;--".to_vec();
    let mut envelope = state_envelope(1, b"bound", 1, 0);
    envelope.group_id = malicious_group.clone();
    assert!(store.add(&envelope, 1).unwrap());
    let access = SubscriptionAccess {
        groups: HashSet::from([malicious_group]),
        ..SubscriptionAccess::default()
    };
    let page = store
        .fetch_authorized(FetchRequest::default(), &access)
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.message_count, 1);
    assert_eq!(
        store.fetch(FetchRequest::default()).unwrap().message_count,
        1
    );
}

#[test]
fn unregistered_access_does_not_receive_groupless_application_data() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    let mut envelope = state_envelope(1, b"groupless", 0, 0);
    envelope.group_id.clear();
    assert!(store.add(&envelope, 1).unwrap());
    let page = store
        .fetch_authorized(FetchRequest::default(), &SubscriptionAccess::default())
        .unwrap();
    assert_eq!(page.message_count, 0);
    assert!(page.items.is_empty());
}

#[test]
fn authorized_history_pages_respect_cursor_bytes_and_order() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    for index in 1u64..=20_000 {
        let mut envelope = state_envelope(0, b"", 0, 0);
        envelope.transport_uid = index.to_be_bytes().to_vec();
        envelope.group_id = vec![if index % 2 == 0 { 1 } else { 2 }; 16];
        store.add(&envelope, index).unwrap();
    }
    let access = SubscriptionAccess {
        groups: HashSet::from([vec![1; 16]]),
        ..SubscriptionAccess::default()
    };
    let started = Instant::now();
    let mut after = 0;
    let mut received = Vec::new();
    loop {
        let page = store
            .fetch_authorized(
                FetchRequest {
                    after_cursor: after,
                    before_cursor: 20_001,
                    limit: 127,
                    max_bytes: 4096,
                    newest_first: false,
                    current_state_only: false,
                    ..FetchRequest::default()
                },
                &access,
            )
            .unwrap();
        assert_eq!(page.message_count, 10_000);
        assert!(page.items.len() <= 127);
        assert!(
            page.items
                .iter()
                .map(|item| item.envelope.as_ref().unwrap().encoded_len())
                .sum::<usize>()
                <= 4096
        );
        for item in &page.items {
            assert!(item.cursor > after);
            assert_eq!(item.envelope.as_ref().unwrap().group_id, vec![1; 16]);
            after = item.cursor;
            received.push(item.cursor);
        }
        if !page.has_more {
            break;
        }
        assert!(!page.items.is_empty());
    }
    assert_eq!(received, (2..=20_000).step_by(2).collect::<Vec<_>>());
    eprintln!("Authorized 10,000-envelope replay: {:?}", started.elapsed());
    let page = store
        .fetch_authorized(
            FetchRequest {
                after_cursor: 10,
                before_cursor: 20,
                limit: 2,
                max_bytes: 4096,
                newest_first: true,
                current_state_only: false,
                ..FetchRequest::default()
            },
            &access,
        )
        .unwrap();
    assert_eq!(
        page.items
            .iter()
            .map(|item| item.cursor)
            .collect::<Vec<_>>(),
        vec![18, 16]
    );
    assert!(page.has_more);
    let page = store
        .fetch_authorized(
            FetchRequest {
                after_cursor: 10,
                before_cursor: 16,
                limit: 2,
                max_bytes: 1,
                newest_first: true,
                current_state_only: false,
                ..FetchRequest::default()
            },
            &access,
        )
        .unwrap();
    assert_eq!(page.items[0].cursor, 14);
    assert_eq!(page.items.len(), 1);
    assert!(page.has_more);
}

#[test]
fn authorized_history_keeps_targeted_discovery_private() {
    use felrax_network_engine::proto::discovery::SealedDiscovery;
    use felrax_network_engine::proto::message::DiscoveryPayload;
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    for target in [1u8, 2, 3] {
        let packet = DiscoveryPacket {
            body: Some(discovery_packet::Body::Sealed(SealedDiscovery {
                target_signing_public_key: vec![target; 32],
                ..Default::default()
            })),
            ..Default::default()
        };
        store
            .add(
                &Envelope {
                    transport_uid: vec![target],
                    body: Some(envelope::Body::Discovery(DiscoveryPayload {
                        packet: packet.encode_to_vec(),
                    })),
                    ..Default::default()
                },
                1,
            )
            .unwrap();
    }
    let access = SubscriptionAccess {
        device_signing_public_key: vec![2; 32],
        ..Default::default()
    };
    let page = store
        .fetch_authorized(
            FetchRequest {
                limit: 1,
                max_bytes: 4096,
                ..Default::default()
            },
            &access,
        )
        .unwrap();
    assert_eq!(page.message_count, 1);
    assert_eq!(page.items.len(), 1);
    assert_eq!(
        page.items[0].envelope.as_ref().unwrap().transport_uid,
        vec![2]
    );
    assert!(!page.has_more);
}

#[test]
fn a_readable_invite_is_never_served() {
    use felrax_network_engine::proto::discovery::GroupInvite;
    use felrax_network_engine::proto::message::DiscoveryPayload;
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    let packet = DiscoveryPacket {
        body: Some(discovery_packet::Body::Invite(GroupInvite {
            group_id: vec![7; 16],
            target_signing_public_key: vec![2; 32],
            ..Default::default()
        })),
        ..Default::default()
    };
    store
        .add(
            &Envelope {
                transport_uid: vec![1],
                body: Some(envelope::Body::Discovery(DiscoveryPayload {
                    packet: packet.encode_to_vec(),
                })),
                ..Default::default()
            },
            1,
        )
        .unwrap();
    let access = SubscriptionAccess {
        groups: HashSet::from([vec![7; 16]]),
        device_signing_public_key: vec![2; 32],
    };
    let page = store
        .fetch_authorized(
            FetchRequest {
                limit: 10,
                max_bytes: 4096,
                ..Default::default()
            },
            &access,
        )
        .unwrap();
    assert!(page.items.is_empty());
}

#[test]
fn a_group_sealed_packet_reaches_only_that_groups_subscribers() {
    use felrax_network_engine::proto::discovery::SealedDiscovery;
    use felrax_network_engine::proto::message::DiscoveryPayload;
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    let packet = DiscoveryPacket {
        version: 1,
        body: Some(discovery_packet::Body::Sealed(SealedDiscovery {
            group_id: vec![7; 16],
            nonce: vec![1; 12],
            ciphertext: vec![1; 32],
            packet_id: vec![3; 16],
            ..Default::default()
        })),
    };
    store
        .add(
            &Envelope {
                transport_uid: vec![1],
                body: Some(envelope::Body::Discovery(DiscoveryPayload {
                    packet: packet.encode_to_vec(),
                })),
                ..Default::default()
            },
            1,
        )
        .unwrap();
    let fetch = |store: &MessageStore, group: u8| {
        store
            .fetch_authorized(
                FetchRequest {
                    limit: 10,
                    max_bytes: 4096,
                    ..Default::default()
                },
                &SubscriptionAccess {
                    groups: HashSet::from([vec![group; 16]]),
                    device_signing_public_key: vec![2; 32],
                },
            )
            .unwrap()
            .items
            .len()
    };
    assert_eq!(fetch(&store, 7), 1);
    assert_eq!(fetch(&store, 8), 0);
}
