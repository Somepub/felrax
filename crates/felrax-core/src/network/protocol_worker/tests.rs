use super::{
    Arc, AtomicBool, GroupMessageWorkerHandle, GroupMessageWorkerResult, GroupWorkerJob,
    GroupWorkerMetrics, LIVE_JOB_BURST, NetworkIngressSource, RwLock, take_next_job,
};
use super::{GroupMessageWorker, NetworkBus, OutboundGroupMessage, outbound::coalesce_outbound};
use crate::{
    felrax_message::{ApplicationContent, Envelope, envelope::Body},
    group::GroupProtocol,
    network::bus::PublishPolicy,
    profile::load_profile_store,
};
use crate::{group, profile};
use prost::Message as _;
use std::time::Duration;

fn message(sequence: u64, key: Option<&[u8]>) -> OutboundGroupMessage {
    OutboundGroupMessage {
        group_id: 7,
        group_name: "test".to_owned(),
        protocol: GroupProtocol::StaticGroupKey,
        epoch: 0,
        summary: sequence.to_string(),
        content: ApplicationContent::default(),
        sequence,
        policy: PublishPolicy {
            coalesce_key: key.map(|key| (vec![7], key.to_vec())),
            persist_state: true,
            retain_state_history: false,
            expires_at: 0,
            state_tombstone: false,
        },
        publication: None,
        object_id: None,
        is_pli: false,
    }
}

#[test]
fn a_burst_of_distinct_state_objects_is_never_dropped() {
    let objects = (0..1_000_u64)
        .map(|index| message(index, Some(format!("feature:{index}").as_bytes())))
        .collect::<Vec<_>>();
    assert_eq!(coalesce_outbound(objects).len(), 1_000);
}

#[test]
fn unpersisted_keyed_updates_stay_bounded_per_group() {
    let updates = (0..1_000_u64)
        .map(|index| {
            let mut update = message(index, Some(format!("move:{index}").as_bytes()));
            update.policy.persist_state = false;
            update
        })
        .collect::<Vec<_>>();
    let kept = coalesce_outbound(updates);
    assert_eq!(kept.len(), 256);
    assert_eq!(kept.last().unwrap().summary, "999");
}

#[test]
fn coalescing_keeps_the_latest_transient_message_and_all_durable_messages() {
    let messages = coalesce_outbound(vec![
        message(1, Some(b"pli")),
        message(2, None),
        message(3, Some(b"pli")),
        message(4, None),
    ]);
    assert_eq!(
        messages
            .iter()
            .map(|message| message.summary.as_str())
            .collect::<Vec<_>>(),
        vec!["2", "3", "4"]
    );
}

#[test]
fn live_inbound_jobs_jump_ahead_of_history_and_history_keeps_progressing() {
    let (live_tx, live_jobs) = crossbeam_channel::bounded(32);
    let (history_tx, jobs) = crossbeam_channel::bounded(32);
    for id in 0..20 {
        assert!(
            live_tx
                .send(GroupWorkerJob::Inbound {
                    envelope: Box::new(Envelope {
                        transport_uid: vec![id],
                        ..Envelope::default()
                    }),
                    source: NetworkIngressSource::Stream,
                })
                .is_ok()
        );
    }
    assert!(
        history_tx
            .send(GroupWorkerJob::Inbound {
                envelope: Box::new(Envelope {
                    transport_uid: vec![99],
                    ..Envelope::default()
                }),
                source: NetworkIngressSource::History,
            })
            .is_ok()
    );

    let mut live_streak = 0;
    for _ in 0..LIVE_JOB_BURST {
        assert!(matches!(
            take_next_job(&live_jobs, &jobs, &mut live_streak),
            Some(GroupWorkerJob::Inbound {
                source: NetworkIngressSource::Stream,
                ..
            })
        ));
    }
    assert!(matches!(
        take_next_job(&live_jobs, &jobs, &mut live_streak),
        Some(GroupWorkerJob::Inbound {
            source: NetworkIngressSource::History,
            ..
        })
    ));
}

#[test]
fn transient_pli_queue_coalescing_does_not_enable_server_state_replacement() {
    let identity = profile::Identity::generate();
    let group =
        group::Group::new_with_protocol(7, "shared", &identity, GroupProtocol::StaticGroupKey);
    let content = ApplicationContent {
        sent_at: 1,
        command: None,
    };
    let envelope = super::group_payload_codec::encode_group_envelope(
        &identity,
        group.id,
        GroupProtocol::StaticGroupKey,
        group.shared_key(),
        1,
        &content,
        &PublishPolicy {
            coalesce_key: Some((vec![7], b"pli".to_vec())),
            persist_state: false,
            ..PublishPolicy::default()
        },
    )
    .unwrap();
    let Some(Body::StaticGroup(payload)) = envelope.body else {
        panic!("expected static-group envelope");
    };
    assert!(payload.state_key.is_empty());
}

#[test]
fn barrier_waits_until_prior_jobs_finish() {
    let directory =
        std::env::temp_dir().join(format!("felrax-protocol-worker-{}", uuid::Uuid::new_v4()));
    let profile_store = load_profile_store(directory);
    let mut worker = GroupMessageWorker::start(profile_store, Arc::new(NetworkBus::new())).unwrap();
    assert!(
        worker
            .handle()
            .submit_group_messages(vec![message(1, None)])
    );
    worker.barrier();
    let snapshot = worker.handle().snapshot();
    assert_eq!(snapshot.queued, 0);
    assert!(snapshot.processed >= 1);
    assert_eq!(snapshot.failed, 1);
    worker.shutdown();
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn replay_barrier_is_polled_while_results_are_drained() {
    let (tx, jobs) = crossbeam_channel::bounded(1);
    let (live_tx, _live_jobs) = crossbeam_channel::bounded(1);
    let (results_tx, results) = crossbeam_channel::bounded(1);
    let mut worker = GroupMessageWorker {
        handle: GroupMessageWorkerHandle {
            tx,
            live_tx,
            metrics: Arc::new(GroupWorkerMetrics::default()),
            runtime_waker: Arc::new(RwLock::new(None)),
            accepting: Arc::new(AtomicBool::new(true)),
        },
        results,
        pending_barrier: None,
        thread: None,
    };
    worker
        .handle
        .tx
        .try_send(GroupWorkerJob::Outbound(Vec::new()))
        .unwrap();
    results_tx
        .try_send(GroupMessageWorkerResult::ProfileChanged)
        .unwrap();
    assert!(!worker.poll_barrier());
    assert!(worker.pending_barrier.is_none());
    assert!(jobs.try_recv().is_ok());
    assert!(!worker.poll_barrier());
    assert!(!worker.poll_barrier());
    assert_eq!(jobs.len(), 1);
    assert!(worker.results.try_recv().is_ok());
    let GroupWorkerJob::Barrier(done) = jobs.try_recv().unwrap() else {
        panic!("expected a replay barrier");
    };
    done.send(()).unwrap();
    assert!(worker.poll_barrier());
    assert!(worker.pending_barrier.is_none());
}

#[test]
fn worker_encrypts_persists_and_publishes_a_valid_shared_key_message() {
    let directory =
        std::env::temp_dir().join(format!("felrax-protocol-worker-{}", uuid::Uuid::new_v4()));
    let profile_store = load_profile_store(directory);
    let group_id = profile_store.edit(|profile| {
        profile
            .groups
            .add("worker-test", &mut profile.identity)
            .unwrap()
    });
    let epoch = profile_store
        .profile()
        .read()
        .groups
        .send_group(group_id)
        .unwrap()
        .key_epoch;
    let network = Arc::new(NetworkBus::new());
    let transport = network.register_transport(1);
    let mut worker = GroupMessageWorker::start(profile_store, network).unwrap();
    let mut outbound = message(1, None);
    outbound.group_id = group_id;
    outbound.group_name = "worker-test".to_owned();
    outbound.protocol = GroupProtocol::StaticGroupKey;
    outbound.epoch = epoch;
    assert!(worker.handle().submit_group_messages(vec![outbound]));
    worker.barrier();

    let bytes = transport.recv_timeout(Duration::from_secs(5)).unwrap();
    let envelope = Envelope::decode(bytes.as_slice()).unwrap();
    let Some(Body::StaticGroup(payload)) = envelope.body else {
        panic!("worker did not publish a shared-key envelope");
    };
    assert!(!payload.ciphertext.is_empty());
    worker.shutdown();
}
