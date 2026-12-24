//! Protocol message processing for the network protocol worker.

use super::{
    GroupMessageWorkerResult, GroupWorkerJob, GroupWorkerMetrics, RuntimeWaker,
    inbound::{InboundOutcome, Predecoded},
};
use crate::{
    envelope::ReplayGuard,
    felrax_message::Envelope,
    group::discovery::DiscoveryServiceHandle,
    network::{bus::NetworkBus, monitor::NetworkIngressSource},
    profile::ProfileStoreHandle,
};
use crossbeam_channel::Sender;
use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, atomic::Ordering},
};
use web_time::{Duration, Instant};

#[cfg(not(target_arch = "wasm32"))]
use super::predecode::{InboundJob, predecode};

#[cfg(test)]
use crate::group::discovery::DiscoveryService;

const INBOUND_DEDUP_CAPACITY: usize = 16_384;
const PERSIST_INTERVAL: Duration = Duration::from_millis(250);

pub(super) struct ProfilePersistence {
    dirty: bool,
    last_save: Instant,
}

impl ProfilePersistence {
    fn new() -> Self {
        Self {
            dirty: false,
            last_save: Instant::now(),
        }
    }

    pub(super) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub(super) fn flush(&mut self, profile_store: &ProfileStoreHandle, force: bool) {
        if self.dirty && (force || self.last_save.elapsed() >= PERSIST_INTERVAL) {
            profile_store.save();
            self.last_save = Instant::now();
            self.dirty = false;
        }
    }
}

pub(super) struct GroupMessageProcessor {
    pub(super) profile_store: ProfileStoreHandle,
    pub(super) network: Arc<NetworkBus>,
    pub(super) discovery: DiscoveryServiceHandle,
    pub(super) replay_guard: ReplayGuard,
    seen_envelope_uids: HashSet<Vec<u8>>,
    seen_envelope_order: VecDeque<Vec<u8>>,
    pub(super) persistence: ProfilePersistence,
}

impl GroupMessageProcessor {
    #[cfg(test)]
    pub(super) fn new(profile_store: ProfileStoreHandle, network: Arc<NetworkBus>) -> Self {
        let discovery = Arc::new(DiscoveryService::new(network.clone()));
        Self::new_with_discovery(profile_store, network, discovery)
    }

    pub(super) fn new_with_discovery(
        profile_store: ProfileStoreHandle,
        network: Arc<NetworkBus>,
        discovery: DiscoveryServiceHandle,
    ) -> Self {
        Self {
            profile_store,
            network,
            discovery,
            replay_guard: ReplayGuard::default(),
            seen_envelope_uids: HashSet::with_capacity(INBOUND_DEDUP_CAPACITY),
            seen_envelope_order: VecDeque::with_capacity(INBOUND_DEDUP_CAPACITY),
            persistence: ProfilePersistence::new(),
        }
    }

    pub(super) fn process(
        &mut self,
        job: GroupWorkerJob,
        results: &Sender<GroupMessageWorkerResult>,
        runtime_waker: &RuntimeWaker,
        metrics: &GroupWorkerMetrics,
    ) {
        metrics.processed.fetch_add(1, Ordering::Relaxed);
        let persist_after = matches!(
            &job,
            GroupWorkerJob::Inbound { .. } | GroupWorkerJob::Outbound(_)
        );
        let force_persist = match &job {
            GroupWorkerJob::Inbound { source, .. } => !source.is_history(),
            GroupWorkerJob::Outbound(_) => true,
            _ => false,
        };
        if persist_after {
            self.persistence.mark_dirty();
        }
        match job {
            GroupWorkerJob::Inbound { envelope, source } => {
                self.deliver_inbound(*envelope, source, None, results, runtime_waker, metrics)
            }
            GroupWorkerJob::Outbound(messages) => {
                self.process_outbound(messages, metrics, results, runtime_waker)
            }
            GroupWorkerJob::Barrier(done) => {
                self.persistence.flush(&self.profile_store, true);
                let _ = done.send(());
                wake(runtime_waker);
            }
            GroupWorkerJob::Stop(done) => {
                self.persistence.flush(&self.profile_store, true);
                let _ = done.send(());
            }
        }
        self.persistence.flush(&self.profile_store, force_persist);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn process_history_batch(
        &mut self,
        batch: Vec<InboundJob>,
        results: &Sender<GroupMessageWorkerResult>,
        runtime_waker: &RuntimeWaker,
        metrics: &GroupWorkerMetrics,
    ) {
        let predecoded = {
            let profile = self.profile_store.profile();
            let profile = profile.read();
            predecode(&profile, &batch)
        };
        metrics
            .processed
            .fetch_add(batch.len() as u64, Ordering::Relaxed);
        self.persistence.mark_dirty();
        for ((envelope, source), predecoded) in batch.into_iter().zip(predecoded) {
            self.deliver_inbound(
                *envelope,
                source,
                predecoded,
                results,
                runtime_waker,
                metrics,
            );
        }
        self.persistence.flush(&self.profile_store, false);
    }

    fn deliver_inbound(
        &mut self,
        envelope: Envelope,
        source: NetworkIngressSource,
        predecoded: Option<Predecoded>,
        results: &Sender<GroupMessageWorkerResult>,
        runtime_waker: &RuntimeWaker,
        metrics: &GroupWorkerMetrics,
    ) {
        if let InboundOutcome::Complete(Some(result)) =
            self.process_inbound(envelope, source, metrics, predecoded)
            && results.send(result).is_ok()
        {
            wake(runtime_waker);
        }
    }

    pub(super) fn accept_envelope_uid(&mut self, transport_uid: &[u8]) -> bool {
        if !self.seen_envelope_uids.insert(transport_uid.to_vec()) {
            return false;
        }
        self.seen_envelope_order.push_back(transport_uid.to_vec());
        if self.seen_envelope_order.len() > INBOUND_DEDUP_CAPACITY
            && let Some(oldest) = self.seen_envelope_order.pop_front()
        {
            self.seen_envelope_uids.remove(&oldest);
        }
        true
    }

    pub(super) fn forget_envelope_uid(&mut self, transport_uid: &[u8]) {
        if self.seen_envelope_uids.remove(transport_uid) {
            self.seen_envelope_order
                .retain(|uid| uid.as_slice() != transport_uid);
        }
    }
}

pub(super) fn wake(runtime_waker: &RuntimeWaker) {
    if let Some(wake_tx) = runtime_waker.read().as_ref() {
        let _ = wake_tx.try_send(());
    }
}

#[cfg(test)]
mod tests {
    use super::super::group_payload_codec::encode_group_envelope;
    use super::{
        Arc, Duration, GroupMessageProcessor, GroupMessageWorkerResult, GroupWorkerJob,
        GroupWorkerMetrics, Instant, NetworkBus, NetworkIngressSource, Ordering, PERSIST_INTERVAL,
        RuntimeWaker,
    };
    use crate::{
        felrax_message::{ApplicationContent, envelope::Body},
        group::GroupProtocol,
        network::bus::PublishPolicy,
        profile::load_profile_store,
    };

    #[test]
    fn shared_key_history_batches_profile_saves_and_barrier_flushes_tail() {
        let directory = std::env::temp_dir().join(format!(
            "felrax-history-persistence-{}",
            uuid::Uuid::new_v4()
        ));
        let profile_store = load_profile_store(directory);
        let envelopes = profile_store.edit(|profile| {
            let group_id = profile
                .groups
                .add("history", &mut profile.identity)
                .unwrap();
            let group = profile.groups.receive_group(group_id).unwrap();
            (1..=32)
                .map(|sequence| {
                    let content = ApplicationContent {
                        sent_at: 1,
                        command: None,
                    };
                    encode_group_envelope(
                        &profile.identity,
                        group_id,
                        GroupProtocol::StaticGroupKey,
                        group.shared_key(),
                        sequence,
                        &content,
                        &PublishPolicy::default(),
                    )
                    .unwrap()
                })
                .collect::<Vec<_>>()
        });
        let mut processor = GroupMessageProcessor::new(profile_store, Arc::new(NetworkBus::new()));
        let (results, received) = crossbeam_channel::bounded(64);
        let (wake_tx, wake_rx) = crossbeam_channel::bounded(1);
        let waker = Arc::new(parking_lot::RwLock::new(Some(wake_tx)));
        let metrics = GroupWorkerMetrics::default();
        let last_save = Instant::now() + Duration::from_secs(60);
        processor.persistence.last_save = last_save;
        for envelope in envelopes {
            processor.process(
                GroupWorkerJob::Inbound {
                    envelope: Box::new(envelope),
                    source: NetworkIngressSource::History,
                },
                &results,
                &waker,
                &metrics,
            );
        }
        assert_eq!(received.len(), 32);
        assert_eq!(metrics.failed.load(Ordering::Relaxed), 0);
        assert!(processor.persistence.dirty);
        assert_eq!(processor.persistence.last_save, last_save);
        processor.persistence.flush(&processor.profile_store, false);
        assert!(processor.persistence.dirty);
        while wake_rx.try_recv().is_ok() {}
        let (done_tx, done_rx) = crossbeam_channel::bounded(1);
        processor.process(GroupWorkerJob::Barrier(done_tx), &results, &waker, &metrics);
        assert!(done_rx.try_recv().is_ok());
        assert!(wake_rx.try_recv().is_ok());
        assert!(!processor.persistence.dirty);
        processor.persistence.mark_dirty();
        processor.persistence.last_save = Instant::now() - PERSIST_INTERVAL;
        processor.persistence.flush(&processor.profile_store, false);
        assert!(!processor.persistence.dirty);
    }

    #[test]
    fn a_history_batch_keeps_order_and_drops_a_tampered_message() {
        let directory =
            std::env::temp_dir().join(format!("felrax-history-batch-{}", uuid::Uuid::new_v4()));
        let profile_store = load_profile_store(directory);
        let mut envelopes = profile_store.edit(|profile| {
            let group_id = profile.groups.add("batch", &mut profile.identity).unwrap();
            let group = profile.groups.receive_group(group_id).unwrap();
            (1..=96)
                .map(|sequence| {
                    encode_group_envelope(
                        &profile.identity,
                        group_id,
                        GroupProtocol::StaticGroupKey,
                        group.shared_key(),
                        sequence,
                        &ApplicationContent {
                            sent_at: sequence,
                            command: None,
                        },
                        &PublishPolicy::default(),
                    )
                    .unwrap()
                })
                .collect::<Vec<_>>()
        });
        if let Some(Body::StaticGroup(payload)) = envelopes[40].body.as_mut() {
            payload.signature[0] ^= 1;
        }
        let mut processor = GroupMessageProcessor::new(profile_store, Arc::new(NetworkBus::new()));
        let (results, received) = crossbeam_channel::bounded(128);
        let metrics = GroupWorkerMetrics::default();
        processor.process_history_batch(
            envelopes
                .into_iter()
                .map(|envelope| (Box::new(envelope), NetworkIngressSource::Snapshot))
                .collect(),
            &results,
            &RuntimeWaker::default(),
            &metrics,
        );
        let delivered = received
            .try_iter()
            .map(|result| match result {
                GroupMessageWorkerResult::Application(application) => application.content.sent_at,
                other => panic!("unexpected worker result {other:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            delivered,
            (1..=96)
                .filter(|sent_at| *sent_at != 41)
                .collect::<Vec<_>>()
        );
        assert_eq!(metrics.failed.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn inbound_envelope_uid_is_accepted_once() {
        let directory =
            std::env::temp_dir().join(format!("felrax-protocol-dedup-{}", uuid::Uuid::new_v4()));
        let profile_store = load_profile_store(directory);
        let mut processor = GroupMessageProcessor::new(profile_store, Arc::new(NetworkBus::new()));

        assert!(processor.accept_envelope_uid(b"message-1"));
        assert!(!processor.accept_envelope_uid(b"message-1"));
        assert!(processor.accept_envelope_uid(b"message-2"));
    }
}
