use super::super::MessageStore;
use super::super::reader::current_timestamp;
use super::{all, snapshot, state_envelope, state_envelope_from, uids};
use crate::subscriptions::SubscriptionAccess;
use felrax_network_engine::proto::message::{FetchRequest, envelope};
use std::{collections::HashSet, fs, path::Path};

#[test]
fn current_state_fetch_keeps_latest_pli_without_erasing_its_archive() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    for version in 1..=3u8 {
        let mut envelope = state_envelope(version, b"sender-pli", version as u64, 0);
        if let Some(envelope::Body::StaticGroup(payload)) = envelope.body.as_mut() {
            payload.retain_state_history = true;
        }
        store.add(&envelope, version as u64).unwrap();
    }
    assert_eq!(all(&mut store).items.len(), 3);
    let snapshot = store
        .fetch(FetchRequest {
            current_state_only: true,
            sender_scoped_state: true,
            newest_first: true,
            limit: 100,
            max_bytes: 4096,
            ..Default::default()
        })
        .unwrap();
    assert!(snapshot.current_state_only);
    assert_eq!(snapshot.items.len(), 1);
    assert_eq!(
        snapshot.items[0].envelope.as_ref().unwrap().transport_uid,
        vec![3]
    );
    assert_eq!(snapshot.high_watermark, 3);
    assert_eq!(snapshot.message_count, 0);
}

#[test]
fn a_sender_cannot_replace_another_senders_state() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    store
        .add(&state_envelope_from(1, 1, b"feature", 5, false), 1)
        .unwrap();
    store
        .add(&state_envelope_from(2, 2, b"feature", u64::MAX, false), 2)
        .unwrap();
    store
        .add(&state_envelope_from(1, 3, b"feature", 6, false), 3)
        .unwrap();

    assert_eq!(uids(&snapshot(&mut store)), vec![vec![2], vec![3]]);
    assert_eq!(uids(&all(&mut store)), vec![vec![2], vec![3]]);
}

#[test]
fn another_senders_tombstone_is_kept_beside_the_state_it_removes() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    store
        .add(&state_envelope_from(1, 1, b"feature", 5, false), 1)
        .unwrap();
    store
        .add(&state_envelope_from(2, 2, b"feature", 1, true), 2)
        .unwrap();

    assert_eq!(uids(&snapshot(&mut store)), vec![vec![1], vec![2]]);
}

#[test]
fn a_stale_update_from_the_same_sender_is_not_stored() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    assert!(
        store
            .add(&state_envelope_from(1, 1, b"feature", 5, false), 1)
            .unwrap()
    );
    assert!(
        !store
            .add(&state_envelope_from(1, 2, b"feature", 4, false), 2)
            .unwrap()
    );
    assert_eq!(uids(&snapshot(&mut store)), vec![vec![1]]);
}

#[test]
fn unsigned_state_metadata_is_stored_as_plain_history() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    let mut envelope = state_envelope(1, b"feature", 1, 0);
    if let Some(envelope::Body::StaticGroup(payload)) = envelope.body.as_mut() {
        payload.state_metadata_signed = false;
    }
    store.add(&envelope, 1).unwrap();

    assert!(snapshot(&mut store).items.is_empty());
    assert_eq!(all(&mut store).items.len(), 1);
}

#[test]
fn a_client_that_does_not_ask_for_sender_scoped_state_gets_no_snapshot() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    store.add(&state_envelope(1, b"feature", 1, 0), 1).unwrap();

    let page = store
        .fetch(FetchRequest {
            current_state_only: true,
            limit: 100,
            max_bytes: 4096,
            ..FetchRequest::default()
        })
        .unwrap();
    assert!(!page.current_state_only);
    assert!(page.items.is_empty());
}

#[test]
fn a_snapshot_is_complete_when_a_group_only_has_plain_history() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    store.add(&state_envelope(1, b"", 0, 0), 1).unwrap();

    let page = snapshot(&mut store);
    assert!(page.current_state_only);
    assert!(page.items.is_empty());
}

#[test]
fn excluding_state_leaves_only_plain_history() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    let mut pli = state_envelope(1, b"pli", 1, 0);
    if let Some(envelope::Body::StaticGroup(payload)) = pli.body.as_mut() {
        payload.retain_state_history = true;
    }
    store.add(&pli, 1).unwrap();
    store.add(&state_envelope(2, b"feature", 1, 0), 2).unwrap();
    store.add(&state_envelope(3, b"", 0, 0), 3).unwrap();

    let plain = store
        .fetch(FetchRequest {
            exclude_state: true,
            limit: 100,
            max_bytes: 4096,
            ..FetchRequest::default()
        })
        .unwrap();
    assert_eq!(uids(&plain), vec![vec![3]]);
    assert_eq!(plain.message_count, 1);
}

#[test]
fn envelopes_stored_before_the_state_index_are_indexed_on_open() {
    let directory =
        std::env::temp_dir().join(format!("felrax-state-index-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join("messages.sqlite3");
    {
        let mut store = MessageStore::open(&path).unwrap();
        store
            .add(&state_envelope_from(1, 1, b"feature", 1, false), 1)
            .unwrap();
        store
            .add(&state_envelope_from(1, 2, b"feature", 2, false), 2)
            .unwrap();
        store.add(&state_envelope(3, b"", 0, 0), 3).unwrap();
        store
            .connection
            .execute_batch(
                "DELETE FROM state_slots; UPDATE envelopes SET state_metadata_trusted=0,state_bearing=0; DELETE FROM metadata WHERE key='state_index_version';",
            )
            .unwrap();
    }
    let mut store = MessageStore::open(&path).unwrap();

    assert_eq!(uids(&snapshot(&mut store)), vec![vec![2]]);
    let plain = store
        .fetch(FetchRequest {
            exclude_state: true,
            limit: 100,
            max_bytes: 4096,
            ..FetchRequest::default()
        })
        .unwrap();
    assert_eq!(uids(&plain), vec![vec![3]]);
    drop(store);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn history_filters_separate_retained_pli_from_normal_replay() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();

    for version in 1..=2u8 {
        let mut pli = state_envelope(version, b"pli", version as u64, 0);
        if let Some(envelope::Body::StaticGroup(payload)) = pli.body.as_mut() {
            payload.retain_state_history = true;
        }
        store.add(&pli, version as u64).unwrap();
    }
    store.add(&state_envelope(3, b"feature", 1, 0), 3).unwrap();
    store.add(&state_envelope(4, b"", 0, 0), 4).unwrap();

    let normal = store
        .fetch(FetchRequest {
            exclude_retained_state_history: true,
            limit: 100,
            max_bytes: 4096,
            ..FetchRequest::default()
        })
        .unwrap();
    assert_eq!(normal.items.len(), 2);
    assert_eq!(normal.message_count, 2);

    let route = store
        .fetch(FetchRequest {
            retained_state_only: true,
            limit: 100,
            max_bytes: 4096,
            ..FetchRequest::default()
        })
        .unwrap();
    assert_eq!(route.items.len(), 2);
    assert_eq!(route.message_count, 2);
}

#[test]
fn current_state_fetch_respects_group_access_and_tombstones() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    let feature = state_envelope(1, b"feature", 1, 0);
    store.add(&feature, 1).unwrap();
    let mut removed = state_envelope(2, b"feature", 2, 0);
    if let Some(envelope::Body::StaticGroup(payload)) = removed.body.as_mut() {
        payload.state_tombstone = true;
    }
    store.add(&removed, 2).unwrap();
    let mut other = state_envelope(3, b"other-group", 1, 0);
    other.group_id = vec![8; 16];
    store.add(&other, 3).unwrap();
    let access = SubscriptionAccess {
        groups: HashSet::from([vec![7; 16]]),
        ..Default::default()
    };
    let snapshot = store
        .fetch_authorized(
            FetchRequest {
                current_state_only: true,
                sender_scoped_state: true,
                limit: 100,
                max_bytes: 4096,
                ..Default::default()
            },
            &access,
        )
        .unwrap();
    assert_eq!(snapshot.items.len(), 1);
    assert_eq!(
        snapshot.items[0].envelope.as_ref().unwrap().transport_uid,
        vec![2]
    );
}

#[test]
fn snapshot_watermark_and_delta_cover_updates_during_paging() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    for uid in 1..=3u8 {
        store
            .add(&state_envelope(uid, &[uid], 1, 0), uid as u64)
            .unwrap();
    }
    let first = store
        .fetch(FetchRequest {
            current_state_only: true,
            sender_scoped_state: true,
            newest_first: true,
            limit: 1,
            max_bytes: 4096,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(first.high_watermark, 3);
    assert_eq!(first.items[0].cursor, 3);
    store.add(&state_envelope(4, &[2], 2, 0), 4).unwrap();
    let second = store
        .fetch(FetchRequest {
            current_state_only: true,
            sender_scoped_state: true,
            newest_first: true,
            before_cursor: first.items[0].cursor,
            limit: 10,
            max_bytes: 4096,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        second
            .items
            .iter()
            .map(|item| item.cursor)
            .collect::<Vec<_>>(),
        vec![1]
    );
    let delta = store
        .fetch(FetchRequest {
            after_cursor: first.high_watermark,
            limit: 10,
            max_bytes: 4096,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        delta
            .items
            .iter()
            .map(|item| item.cursor)
            .collect::<Vec<_>>(),
        vec![4]
    );
}

#[test]
fn expired_latest_pli_leaves_route_archive_intact() {
    let mut store = MessageStore::open(Path::new(":memory:")).unwrap();
    let mut envelope = state_envelope(1, b"pli", 1, current_timestamp().saturating_sub(1));
    if let Some(envelope::Body::StaticGroup(payload)) = envelope.body.as_mut() {
        payload.retain_state_history = true;
    }
    store.add(&envelope, current_timestamp()).unwrap();
    let snapshot = store
        .fetch(FetchRequest {
            current_state_only: true,
            sender_scoped_state: true,
            limit: 100,
            max_bytes: 4096,
            ..Default::default()
        })
        .unwrap();
    assert!(snapshot.items.is_empty());
    assert_eq!(all(&mut store).items.len(), 1);
}
