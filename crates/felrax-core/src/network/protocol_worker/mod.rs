//! Inbound and outbound protocol message processing.

use crate::{
    felrax_message::{ApplicationContent, Envelope},
    group::{self, GroupId, GroupProtocol},
    network::bus::{PublishObserver, PublishPolicy},
    network::{bus::NetworkBus, monitor::NetworkIngressSource},
    profile::ProfileStoreHandle,
};
use crossbeam_channel::{Receiver, Sender, TrySendError};
use parking_lot::RwLock;
use processor::GroupMessageProcessor;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};
use web_time::Instant;

mod inbound;
mod inbound_independent;
mod independent;
mod outbound;
#[cfg(not(target_arch = "wasm32"))]
mod predecode;
mod processor;

const JOB_CAPACITY: usize = 8_192;
const RESULT_CAPACITY: usize = JOB_CAPACITY * 2;
const LIVE_JOB_BURST: usize = 16;
#[cfg(not(target_arch = "wasm32"))]
const HISTORY_BATCH: usize = 256;

#[derive(Debug, Clone)]
pub struct DecodedGroupApplication {
    pub envelope: Envelope,
    pub group_id: GroupId,
    pub group_name: String,
    pub content: ApplicationContent,
    pub sequence: u64,
    pub sender_device_id: String,
    pub sender_public_key: [u8; 32],
    pub self_sender: bool,
    pub member_activity_changed: bool,
    pub transport_size: usize,
    pub source: NetworkIngressSource,
}

#[derive(Debug)]
pub enum GroupMessageWorkerResult {
    Application(Box<DecodedGroupApplication>),
    ProfileChanged,
    OutboundCompleted(Vec<OutboundObjectUpdate>),
    PliCompleted { group_id: GroupId, success: bool },
}

#[derive(Debug, Clone)]
pub struct OutboundObjectUpdate {
    pub object_id: String,
    pub group_id: GroupId,
    pub envelope_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct OutboundGroupMessage {
    pub group_id: GroupId,
    pub group_name: String,
    pub protocol: GroupProtocol,
    pub epoch: u64,
    pub summary: String,
    pub content: ApplicationContent,
    pub sequence: u64,
    pub policy: PublishPolicy,
    pub publication: Option<PublishObserver>,
    pub object_id: Option<String>,
    pub is_pli: bool,
}

enum GroupWorkerJob {
    Inbound {
        envelope: Box<Envelope>,
        source: NetworkIngressSource,
    },
    Outbound(Vec<OutboundGroupMessage>),
    Barrier(Sender<()>),
    Stop(Sender<()>),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GroupMessageWorkerSnapshot {
    pub queued: usize,
    pub processed: u64,
    pub failed: u64,
    pub coalesced: u64,
    pub deduplicated: u64,
    pub gaps_held: u64,
    pub gaps_recovered: u64,
    pub gaps_expired: u64,
    pub last_work_ms: u64,
}

type RuntimeWaker = Arc<RwLock<Option<Sender<()>>>>;

#[derive(Default)]
struct GroupWorkerMetrics {
    queued: AtomicUsize,
    processed: AtomicU64,
    failed: AtomicU64,
    coalesced: AtomicU64,
    deduplicated: AtomicU64,
    gaps_held: AtomicU64,
    gaps_recovered: AtomicU64,
    gaps_expired: AtomicU64,
    last_work_ms: AtomicU64,
}

impl GroupWorkerMetrics {
    fn snapshot(&self) -> GroupMessageWorkerSnapshot {
        GroupMessageWorkerSnapshot {
            queued: self.queued.load(Ordering::Relaxed),
            processed: self.processed.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            coalesced: self.coalesced.load(Ordering::Relaxed),
            deduplicated: self.deduplicated.load(Ordering::Relaxed),
            gaps_held: self.gaps_held.load(Ordering::Relaxed),
            gaps_recovered: self.gaps_recovered.load(Ordering::Relaxed),
            gaps_expired: self.gaps_expired.load(Ordering::Relaxed),
            last_work_ms: self.last_work_ms.load(Ordering::Relaxed),
        }
    }
}

#[derive(Clone)]
pub struct GroupMessageWorkerHandle {
    tx: Sender<GroupWorkerJob>,
    live_tx: Sender<GroupWorkerJob>,
    runtime_waker: RuntimeWaker,
    metrics: Arc<GroupWorkerMetrics>,
    accepting: Arc<AtomicBool>,
}

impl GroupMessageWorkerHandle {
    pub fn submit_inbound(&self, envelope: Envelope, source: NetworkIngressSource) -> bool {
        let kind = if source.is_route_history() {
            "route-history inbound"
        } else if source.is_history() {
            "history inbound"
        } else {
            "inbound"
        };
        self.try_submit(
            GroupWorkerJob::Inbound {
                envelope: Box::new(envelope),
                source,
            },
            kind,
        )
    }

    pub fn submit_group_messages(&self, messages: Vec<OutboundGroupMessage>) -> bool {
        if messages.is_empty() {
            return true;
        }
        self.try_submit(GroupWorkerJob::Outbound(messages), "outbound")
    }

    pub fn set_runtime_waker(&self, wake_tx: Sender<()>) {
        *self.runtime_waker.write() = Some(wake_tx);
    }

    pub fn snapshot(&self) -> GroupMessageWorkerSnapshot {
        self.metrics.snapshot()
    }

    fn try_submit(&self, job: GroupWorkerJob, kind: &str) -> bool {
        if !self.accepting.load(Ordering::Acquire) {
            log::warn!("Rejecting group-message {kind} job while worker is stopping");
            return false;
        }
        let live = matches!(
            &job,
            GroupWorkerJob::Inbound {
                source: NetworkIngressSource::Stream,
                ..
            }
        );
        let sender = if live { &self.live_tx } else { &self.tx };
        match sender.try_send(job) {
            Ok(()) => {
                self.metrics.queued.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(TrySendError::Full(_)) => {
                let inbound = kind.contains("inbound");
                if !inbound {
                    self.metrics.failed.fetch_add(1, Ordering::Relaxed);
                    log::error!("Group-message worker queue is full; rejected {kind} job");
                } else {
                    log::trace!(
                        "Group-message worker queue is full; applying backpressure for {kind} job"
                    );
                }
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                self.metrics.failed.fetch_add(1, Ordering::Relaxed);
                log::error!("Group-message worker is unavailable; rejected {kind} job");
                false
            }
        }
    }
}

pub struct GroupMessageWorker {
    handle: GroupMessageWorkerHandle,
    results: Receiver<GroupMessageWorkerResult>,
    pending_barrier: Option<Receiver<()>>,
    #[cfg(not(target_arch = "wasm32"))]
    thread: Option<std::thread::JoinHandle<()>>,
    #[cfg(target_arch = "wasm32")]
    jobs: Receiver<GroupWorkerJob>,
    #[cfg(target_arch = "wasm32")]
    live_jobs: Receiver<GroupWorkerJob>,
    #[cfg(target_arch = "wasm32")]
    live_job_streak: usize,
    #[cfg(target_arch = "wasm32")]
    result_tx: Sender<GroupMessageWorkerResult>,
    #[cfg(target_arch = "wasm32")]
    processor: GroupMessageProcessor,
}

impl GroupMessageWorker {
    pub fn start(
        profile_store: ProfileStoreHandle,
        network: Arc<NetworkBus>,
    ) -> Result<Self, String> {
        let discovery = Arc::new(group::discovery::DiscoveryService::new(network.clone()));
        Self::start_with_discovery(profile_store, network, discovery)
    }

    pub fn start_with_discovery(
        profile_store: ProfileStoreHandle,
        network: Arc<NetworkBus>,
        discovery: group::discovery::DiscoveryServiceHandle,
    ) -> Result<Self, String> {
        let (tx, jobs) = crossbeam_channel::bounded(JOB_CAPACITY);
        let (live_tx, live_jobs) = crossbeam_channel::bounded(JOB_CAPACITY);
        let (result_tx, results) = crossbeam_channel::bounded(RESULT_CAPACITY);
        let runtime_waker = RuntimeWaker::default();
        let metrics = Arc::new(GroupWorkerMetrics::default());
        let accepting = Arc::new(AtomicBool::new(true));
        let handle = GroupMessageWorkerHandle {
            tx,
            live_tx,
            runtime_waker: runtime_waker.clone(),
            metrics: metrics.clone(),
            accepting: accepting.clone(),
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            let accepting_for_thread = accepting.clone();
            let thread = std::thread::Builder::new()
                .name("felrax-group-worker".to_owned())
                .spawn(move || {
                    run_worker(
                        GroupMessageProcessor::new_with_discovery(
                            profile_store,
                            network,
                            discovery,
                        ),
                        jobs,
                        live_jobs,
                        result_tx,
                        runtime_waker,
                        metrics,
                    );
                    accepting_for_thread.store(false, Ordering::Release);
                })
                .map_err(|error| format!("failed to start group-message worker: {error}"))?;
            Ok(Self {
                handle,
                results,
                pending_barrier: None,
                thread: Some(thread),
            })
        }

        #[cfg(target_arch = "wasm32")]
        {
            Ok(Self {
                handle,
                results,
                pending_barrier: None,
                jobs,
                live_jobs,
                live_job_streak: 0,
                result_tx,
                processor: GroupMessageProcessor::new_with_discovery(
                    profile_store,
                    network,
                    discovery,
                ),
            })
        }
    }

    pub fn handle(&self) -> GroupMessageWorkerHandle {
        self.handle.clone()
    }

    pub fn try_recv(&self) -> Option<GroupMessageWorkerResult> {
        self.results.try_recv().ok()
    }

    pub fn has_results(&self) -> bool {
        !self.results.is_empty()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn pump(&mut self) {}

    #[cfg(target_arch = "wasm32")]
    pub fn pump(&mut self) {
        let started = Instant::now();
        for _ in 0..8 {
            let Some(job) = take_next_job(&self.live_jobs, &self.jobs, &mut self.live_job_streak)
            else {
                break;
            };
            self.process_inline(job);
            if started.elapsed() >= web_time::Duration::from_millis(2) {
                break;
            }
        }
        self.processor
            .persistence
            .flush(&self.processor.profile_store, false);
    }

    pub fn barrier(&mut self) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        if self.handle.tx.send(GroupWorkerJob::Barrier(tx)).is_ok() {
            self.wait_for_control(rx);
        }
    }

    pub fn poll_barrier(&mut self) -> bool {
        if self.pending_barrier.is_none() {
            let (tx, rx) = crossbeam_channel::bounded(1);
            if self
                .handle
                .tx
                .try_send(GroupWorkerJob::Barrier(tx))
                .is_err()
            {
                return false;
            }
            self.pending_barrier = Some(rx);
        }
        if self
            .pending_barrier
            .as_ref()
            .is_some_and(|rx| rx.try_recv().is_ok())
        {
            self.pending_barrier = None;
            true
        } else {
            false
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn wait_for_control(&mut self, rx: Receiver<()>) {
        let _ = rx.recv();
    }

    #[cfg(target_arch = "wasm32")]
    fn wait_for_control(&mut self, rx: Receiver<()>) {
        while rx.try_recv().is_err() {
            let Some(job) = take_next_job(&self.live_jobs, &self.jobs, &mut self.live_job_streak)
            else {
                break;
            };
            self.process_inline(job);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn process_inline(&mut self, job: GroupWorkerJob) {
        if matches!(
            &job,
            GroupWorkerJob::Inbound { .. } | GroupWorkerJob::Outbound(_)
        ) {
            self.handle.metrics.queued.fetch_sub(1, Ordering::Relaxed);
        }
        let job = if let GroupWorkerJob::Outbound(messages) = job {
            let before = messages.len();
            let messages = outbound::coalesce_outbound(messages);
            self.handle
                .metrics
                .coalesced
                .fetch_add((before - messages.len()) as u64, Ordering::Relaxed);
            GroupWorkerJob::Outbound(messages)
        } else {
            job
        };
        let started = Instant::now();
        self.processor.process(
            job,
            &self.result_tx,
            &self.handle.runtime_waker,
            &self.handle.metrics,
        );
        self.handle.metrics.last_work_ms.store(
            started.elapsed().as_millis().min(u64::MAX as u128) as u64,
            Ordering::Relaxed,
        );
    }

    pub fn shutdown(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.thread.is_none() {
                return;
            }
            self.handle.accepting.store(false, Ordering::Release);
            let (tx, rx) = crossbeam_channel::bounded(1);
            if self.handle.tx.send(GroupWorkerJob::Stop(tx)).is_ok() {
                let _ = rx.recv();
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            if !self.handle.accepting.swap(false, Ordering::AcqRel) {
                return;
            }
            let (tx, rx) = crossbeam_channel::bounded(1);
            if self.handle.tx.send(GroupWorkerJob::Stop(tx)).is_ok() {
                self.wait_for_control(rx);
            }
        }
    }
}

impl Drop for GroupMessageWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn take_next_job(
    live_jobs: &Receiver<GroupWorkerJob>,
    jobs: &Receiver<GroupWorkerJob>,
    live_job_streak: &mut usize,
) -> Option<GroupWorkerJob> {
    if *live_job_streak < LIVE_JOB_BURST
        && let Ok(job) = live_jobs.try_recv()
    {
        *live_job_streak = live_job_streak.saturating_add(1);
        return Some(job);
    }
    if let Ok(job) = jobs.try_recv() {
        *live_job_streak = 0;
        return Some(job);
    }
    match live_jobs.try_recv() {
        Ok(job) => {
            *live_job_streak = live_job_streak.saturating_add(1);
            Some(job)
        }
        Err(_) => None,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run_worker(
    mut processor: GroupMessageProcessor,
    jobs: Receiver<GroupWorkerJob>,
    live_jobs: Receiver<GroupWorkerJob>,
    results: Sender<GroupMessageWorkerResult>,
    runtime_waker: RuntimeWaker,
    metrics: Arc<GroupWorkerMetrics>,
) {
    let mut pending = None;
    let mut live_job_streak = 0;
    loop {
        let was_pending = pending.is_some();
        let job = match pending.take() {
            Some(job) => job,
            None => match take_next_job(&live_jobs, &jobs, &mut live_job_streak) {
                Some(job) => job,
                None if processor.persistence.is_dirty() => {
                    crossbeam_channel::select! {
                        recv(live_jobs) -> result => match result {
                            Ok(job) => {
                                live_job_streak = live_job_streak.saturating_add(1);
                                job
                            }
                            Err(_) => {
                                processor.persistence.flush(&processor.profile_store, true);
                                break;
                            }
                        },
                        recv(jobs) -> result => match result {
                            Ok(job) => {
                                live_job_streak = 0;
                                job
                            }
                            Err(_) => {
                                processor.persistence.flush(&processor.profile_store, true);
                                break;
                            }
                        },
                        default(std::time::Duration::from_millis(250)) => {
                            processor.persistence.flush(&processor.profile_store, false);
                            continue;
                        }
                    }
                }
                None => crossbeam_channel::select! {
                    recv(live_jobs) -> result => match result {
                        Ok(job) => {
                            live_job_streak = live_job_streak.saturating_add(1);
                            job
                        }
                        Err(_) => {
                            processor.persistence.flush(&processor.profile_store, true);
                            break;
                        }
                    },
                    recv(jobs) -> result => match result {
                        Ok(job) => {
                            live_job_streak = 0;
                            job
                        }
                        Err(_) => {
                            processor.persistence.flush(&processor.profile_store, true);
                            break;
                        }
                    },
                },
            },
        };
        if !was_pending
            && matches!(
                &job,
                GroupWorkerJob::Inbound { .. } | GroupWorkerJob::Outbound(_)
            )
        {
            metrics.queued.fetch_sub(1, Ordering::Relaxed);
        }
        let job = if let GroupWorkerJob::Outbound(mut messages) = job {
            let mut priority_job = None;
            while let Ok(next) = jobs.try_recv() {
                match next {
                    GroupWorkerJob::Outbound(next_messages) => {
                        metrics.queued.fetch_sub(1, Ordering::Relaxed);
                        messages.extend(next_messages);
                    }
                    barrier @ (GroupWorkerJob::Barrier(_) | GroupWorkerJob::Stop(_)) => {
                        pending = Some(barrier);
                        break;
                    }
                    other => {
                        if matches!(
                            &other,
                            GroupWorkerJob::Inbound { .. } | GroupWorkerJob::Outbound(_)
                        ) {
                            metrics.queued.fetch_sub(1, Ordering::Relaxed);
                        }
                        priority_job = Some(other);
                        break;
                    }
                }
            }
            let before = messages.len();
            let messages = outbound::coalesce_outbound(messages);
            metrics
                .coalesced
                .fetch_add((before - messages.len()) as u64, Ordering::Relaxed);
            let outbound_job = GroupWorkerJob::Outbound(messages);
            if let Some(priority_job) = priority_job {
                pending = Some(outbound_job);
                priority_job
            } else {
                outbound_job
            }
        } else {
            job
        };
        let started = Instant::now();
        let stop = matches!(&job, GroupWorkerJob::Stop(_));
        match job {
            GroupWorkerJob::Inbound { envelope, source } if source.is_history() => {
                let mut batch = vec![(envelope, source)];
                while batch.len() < HISTORY_BATCH && pending.is_none() {
                    match jobs.try_recv() {
                        Ok(GroupWorkerJob::Inbound { envelope, source }) if source.is_history() => {
                            metrics.queued.fetch_sub(1, Ordering::Relaxed);
                            batch.push((envelope, source));
                        }
                        Ok(other) => {
                            if matches!(
                                &other,
                                GroupWorkerJob::Inbound { .. } | GroupWorkerJob::Outbound(_)
                            ) {
                                metrics.queued.fetch_sub(1, Ordering::Relaxed);
                            }
                            pending = Some(other);
                        }
                        Err(_) => break,
                    }
                }
                processor.process_history_batch(batch, &results, &runtime_waker, &metrics);
            }
            job => processor.process(job, &results, &runtime_waker, &metrics),
        }
        metrics.last_work_ms.store(
            started.elapsed().as_millis().min(u64::MAX as u128) as u64,
            Ordering::Relaxed,
        );
        if stop {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
