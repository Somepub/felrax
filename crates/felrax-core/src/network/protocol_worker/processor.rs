use super::{
    GroupMessageWorkerResult, GroupWorkerJob, GroupWorkerMetrics, RuntimeWaker,
    inbound::InboundOutcome,
};
#[cfg(test)]
use crate::group::discovery::DiscoveryService;
use crate::{
    diagnostics::short_binary_id,
    envelope::ReplayGuard,
    felrax_message::{Envelope, envelope::Body},
    group::discovery::DiscoveryServiceHandle,
    network::bus::NetworkBus,
    network::monitor::NetworkIngressSource,
    profile::ProfileStoreHandle,
};
use crossbeam_channel::Sender;
use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, atomic::Ordering},
};
use web_time::{Duration, Instant};

const INBOUND_DEDUP_CAPACITY: usize = 16_384;
const MLS_GAP_CAPACITY: usize = 2_048;
const MLS_GAP_TTL: web_time::Duration = web_time::Duration::from_secs(15);
const MLS_GAP_RETRY: web_time::Duration = web_time::Duration::from_millis(100);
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

struct PendingInbound {
    envelope: Envelope,
    source: NetworkIngressSource,
    queued_at: Instant,
}

pub(super) struct GroupMessageProcessor {
    pub(super) profile_store: ProfileStoreHandle,
    pub(super) network: Arc<NetworkBus>,
    pub(super) discovery: DiscoveryServiceHandle,
    pub(super) replay_guard: ReplayGuard,
    seen_envelope_uids: HashSet<Vec<u8>>,
    seen_envelope_order: VecDeque<Vec<u8>>,
    pending_mls_gaps: VecDeque<PendingInbound>,
    last_mls_gap_retry: Instant,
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
            pending_mls_gaps: VecDeque::new(),
            last_mls_gap_retry: Instant::now(),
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
        self.retry_pending_mls_gaps(results, runtime_waker, metrics);

        let persist_after = matches!(
            &job,
            GroupWorkerJob::Inbound { .. } | GroupWorkerJob::Outbound(_)
        );
        let force_persist = match &job {
            GroupWorkerJob::Inbound { envelope, source } => {
                !source.is_history() || matches!(envelope.body, Some(Body::Mls(_)))
            }
            GroupWorkerJob::Outbound(_) => true,
            _ => false,
        };
        if persist_after {
            self.persistence.mark_dirty();
        }
        match job {
            GroupWorkerJob::Inbound { envelope, source } => {
                let pending_envelope = envelope.clone();
                let pending_source = source.clone();
                match self.process_inbound(envelope, source, metrics, true) {
                    InboundOutcome::Complete(Some(result)) => {
                        if results.send(result).is_ok() {
                            wake(runtime_waker);
                        }
                    }
                    InboundOutcome::Pending => {
                        self.enqueue_mls_gap(pending_envelope, pending_source, metrics);
                    }
                    _ => {}
                }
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

    fn enqueue_mls_gap(
        &mut self,
        envelope: Envelope,
        source: NetworkIngressSource,
        metrics: &GroupWorkerMetrics,
    ) {
        let transport_uid = envelope.transport_uid.clone();
        if self.pending_mls_gaps.len() >= MLS_GAP_CAPACITY {
            if let Some(expired) = self.pending_mls_gaps.pop_front() {
                self.network
                    .monitor()
                    .mark_discarded(&expired.envelope.transport_uid, "mls-gap-overflow");
                metrics.gaps_expired.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.pending_mls_gaps.push_back(PendingInbound {
            envelope,
            source,
            queued_at: Instant::now(),
        });
        self.network
            .monitor()
            .mark_deferred(&transport_uid, "mls-gap");
        metrics.gaps_held.fetch_add(1, Ordering::Relaxed);
    }

    fn retry_pending_mls_gaps(
        &mut self,
        results: &Sender<GroupMessageWorkerResult>,
        runtime_waker: &RuntimeWaker,
        metrics: &GroupWorkerMetrics,
    ) {
        if self.pending_mls_gaps.is_empty() || self.last_mls_gap_retry.elapsed() < MLS_GAP_RETRY {
            return;
        }
        self.last_mls_gap_retry = Instant::now();
        let attempts = self.pending_mls_gaps.len().min(64);
        for _ in 0..attempts {
            let Some(pending) = self.pending_mls_gaps.pop_front() else {
                break;
            };
            if pending.queued_at.elapsed() >= MLS_GAP_TTL {
                self.network
                    .monitor()
                    .mark_discarded(&pending.envelope.transport_uid, "mls-gap-timeout");
                metrics.gaps_expired.fetch_add(1, Ordering::Relaxed);
                log::warn!(
                    "MLS gap recovery expired message={} after {}s; group resynchronization is required",
                    short_binary_id(&pending.envelope.transport_uid),
                    MLS_GAP_TTL.as_secs()
                );
                continue;
            }
            let retry_envelope = pending.envelope.clone();
            let retry_source = pending.source.clone();
            match self.process_inbound(retry_envelope, retry_source, metrics, false) {
                InboundOutcome::Pending => self.pending_mls_gaps.push_back(pending),
                InboundOutcome::Complete(Some(result)) => {
                    metrics.gaps_recovered.fetch_add(1, Ordering::Relaxed);
                    self.network
                        .monitor()
                        .mark_replayed(&pending.envelope.transport_uid);
                    if results.send(result).is_ok() {
                        wake(runtime_waker);
                    }
                }
                InboundOutcome::Complete(None) => {
                    metrics.gaps_recovered.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    pub(super) fn accept_envelope_uid(&mut self, transport_uid: &[u8]) -> bool {
        if !self.seen_envelope_uids.insert(transport_uid.to_vec()) {
            return false;
        }
        self.seen_envelope_order.push_back(transport_uid.to_vec());
        if self.seen_envelope_order.len() > INBOUND_DEDUP_CAPACITY {
            if let Some(oldest) = self.seen_envelope_order.pop_front() {
                self.seen_envelope_uids.remove(&oldest);
            }
        }
        true
    }
}

pub(super) fn wake(runtime_waker: &RuntimeWaker) {
    if let Some(wake_tx) = runtime_waker.read().as_ref() {
        let _ = wake_tx.try_send(());
    }
}

#[cfg(test)]
mod tests {
    use super::super::independent::encode_group_envelope;
    use super::*;
    use crate::{
        felrax_message::ApplicationContent, group::GroupProtocol, network::bus::PublishPolicy,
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
                        sequence,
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
                    envelope,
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
