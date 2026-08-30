use crate::{
    felrax_message::Envelope,
    network::{bus::NetworkBus, monitor::NetworkIngressSource},
    profile::ProfileStoreHandle,
};
use crossbeam_channel::{Receiver, Sender, TrySendError};
use parking_lot::RwLock;
use processor::MlsProcessor;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};
use web_time::Instant;

mod processor;
mod types;

use types::MlsWorkerJob;
pub use types::*;

const JOB_CAPACITY: usize = 8_192;
const RESULT_CAPACITY: usize = JOB_CAPACITY * 2;

type RuntimeWaker = Arc<RwLock<Option<Sender<()>>>>;

#[derive(Default)]
struct MlsWorkerMetrics {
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

impl MlsWorkerMetrics {
    fn snapshot(&self) -> MlsWorkerSnapshot {
        MlsWorkerSnapshot {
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
pub struct MlsWorkerHandle {
    tx: Sender<MlsWorkerJob>,
    runtime_waker: RuntimeWaker,
    metrics: Arc<MlsWorkerMetrics>,
    accepting: Arc<AtomicBool>,
}

impl MlsWorkerHandle {
    pub fn submit_inbound(&self, envelope: Envelope, source: NetworkIngressSource) -> bool {
        self.try_submit(MlsWorkerJob::Inbound { envelope, source }, "inbound")
    }

    pub fn submit_outbound(&self, messages: Vec<OutboundMlsMessage>) -> bool {
        if messages.is_empty() {
            return true;
        }
        self.try_submit(MlsWorkerJob::Outbound(messages), "outbound")
    }

    pub fn set_runtime_waker(&self, wake_tx: Sender<()>) {
        *self.runtime_waker.write() = Some(wake_tx);
    }

    pub fn snapshot(&self) -> MlsWorkerSnapshot {
        self.metrics.snapshot()
    }

    fn try_submit(&self, job: MlsWorkerJob, kind: &str) -> bool {
        if !self.accepting.load(Ordering::Acquire) {
            log::warn!("Rejecting MLS {kind} job while worker is stopping");
            return false;
        }
        match self.tx.try_send(job) {
            Ok(()) => {
                self.metrics.queued.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(TrySendError::Full(_)) => {
                self.metrics.failed.fetch_add(1, Ordering::Relaxed);
                log::error!("MLS worker queue is full; rejected {kind} job");
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                self.metrics.failed.fetch_add(1, Ordering::Relaxed);
                log::error!("MLS worker is unavailable; rejected {kind} job");
                false
            }
        }
    }
}

pub struct MlsWorker {
    handle: MlsWorkerHandle,
    results: Receiver<MlsWorkerResult>,
    #[cfg(not(target_arch = "wasm32"))]
    thread: Option<std::thread::JoinHandle<()>>,
    #[cfg(target_arch = "wasm32")]
    jobs: Receiver<MlsWorkerJob>,
    #[cfg(target_arch = "wasm32")]
    result_tx: Sender<MlsWorkerResult>,
    #[cfg(target_arch = "wasm32")]
    processor: MlsProcessor,
}

impl MlsWorker {
    pub fn start(profile_store: ProfileStoreHandle, network: Arc<NetworkBus>) -> Self {
        let (tx, jobs) = crossbeam_channel::bounded(JOB_CAPACITY);
        let (result_tx, results) = crossbeam_channel::bounded(RESULT_CAPACITY);
        let runtime_waker = RuntimeWaker::default();
        let metrics = Arc::new(MlsWorkerMetrics::default());
        let accepting = Arc::new(AtomicBool::new(true));
        let handle = MlsWorkerHandle {
            tx,
            runtime_waker: runtime_waker.clone(),
            metrics: metrics.clone(),
            accepting: accepting.clone(),
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            let thread = std::thread::Builder::new()
                .name("felrax-mls-worker".to_owned())
                .spawn(move || {
                    run_worker(
                        MlsProcessor::new(profile_store, network),
                        jobs,
                        result_tx,
                        runtime_waker,
                        metrics,
                    );
                    accepting.store(false, Ordering::Release);
                })
                .expect("failed to start MLS worker");
            Self {
                handle,
                results,
                thread: Some(thread),
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            Self {
                handle,
                results,
                jobs,
                result_tx,
                processor: MlsProcessor::new(profile_store, network),
            }
        }
    }

    pub fn handle(&self) -> MlsWorkerHandle {
        self.handle.clone()
    }

    pub fn try_recv(&self) -> Option<MlsWorkerResult> {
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
            let Ok(job) = self.jobs.try_recv() else {
                break;
            };
            self.process_inline(job);
            if started.elapsed() >= web_time::Duration::from_millis(2) {
                break;
            }
        }
    }

    pub fn barrier(&mut self) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        if self.handle.tx.send(MlsWorkerJob::Barrier(tx)).is_ok() {
            self.wait_for_control(rx);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn wait_for_control(&mut self, rx: Receiver<()>) {
        let _ = rx.recv();
    }

    #[cfg(target_arch = "wasm32")]
    fn wait_for_control(&mut self, rx: Receiver<()>) {
        while rx.try_recv().is_err() {
            let Ok(job) = self.jobs.try_recv() else {
                break;
            };
            self.process_inline(job);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn process_inline(&mut self, job: MlsWorkerJob) {
        if matches!(
            &job,
            MlsWorkerJob::Inbound { .. } | MlsWorkerJob::Outbound(_)
        ) {
            self.handle.metrics.queued.fetch_sub(1, Ordering::Relaxed);
        }
        let job = if let MlsWorkerJob::Outbound(messages) = job {
            let before = messages.len();
            let messages = coalesce_outbound(messages);
            self.handle
                .metrics
                .coalesced
                .fetch_add((before - messages.len()) as u64, Ordering::Relaxed);
            MlsWorkerJob::Outbound(messages)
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
        self.handle
            .metrics
            .processed
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn shutdown(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.thread.is_none() {
                return;
            }
            self.handle.accepting.store(false, Ordering::Release);
            let (tx, rx) = crossbeam_channel::bounded(1);
            if self.handle.tx.send(MlsWorkerJob::Stop(tx)).is_ok() {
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
            if self.handle.tx.send(MlsWorkerJob::Stop(tx)).is_ok() {
                self.wait_for_control(rx);
            }
        }
    }
}

impl Drop for MlsWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run_worker(
    mut processor: MlsProcessor,
    jobs: Receiver<MlsWorkerJob>,
    results: Sender<MlsWorkerResult>,
    runtime_waker: RuntimeWaker,
    metrics: Arc<MlsWorkerMetrics>,
) {
    let mut pending = None;
    loop {
        let job = match pending.take() {
            Some(job) => job,
            None => match jobs.recv() {
                Ok(job) => job,
                Err(_) => break,
            },
        };
        if matches!(
            &job,
            MlsWorkerJob::Inbound { .. } | MlsWorkerJob::Outbound(_)
        ) {
            metrics.queued.fetch_sub(1, Ordering::Relaxed);
        }
        let job = if let MlsWorkerJob::Outbound(mut messages) = job {
            while let Ok(next) = jobs.try_recv() {
                if matches!(
                    &next,
                    MlsWorkerJob::Inbound { .. } | MlsWorkerJob::Outbound(_)
                ) {
                    metrics.queued.fetch_sub(1, Ordering::Relaxed);
                }
                match next {
                    MlsWorkerJob::Outbound(next_messages) => messages.extend(next_messages),
                    other => {
                        if matches!(
                            &other,
                            MlsWorkerJob::Inbound { .. } | MlsWorkerJob::Outbound(_)
                        ) {
                            metrics.queued.fetch_add(1, Ordering::Relaxed);
                        }
                        pending = Some(other);
                        break;
                    }
                }
            }
            let before = messages.len();
            let messages = coalesce_outbound(messages);
            metrics
                .coalesced
                .fetch_add((before - messages.len()) as u64, Ordering::Relaxed);
            MlsWorkerJob::Outbound(messages)
        } else {
            job
        };
        let started = Instant::now();
        let stop = matches!(&job, MlsWorkerJob::Stop(_));
        processor.process(job, &results, &runtime_waker, &metrics);
        metrics.last_work_ms.store(
            started.elapsed().as_millis().min(u64::MAX as u128) as u64,
            Ordering::Relaxed,
        );
        metrics.processed.fetch_add(1, Ordering::Relaxed);
        if stop {
            break;
        }
    }
}

fn coalesce_outbound(messages: Vec<OutboundMlsMessage>) -> Vec<OutboundMlsMessage> {
    let mut result = Vec::<Option<OutboundMlsMessage>>::with_capacity(messages.len());
    let mut positions = HashMap::<(Vec<u8>, Vec<u8>), usize>::new();
    for message in messages {
        if let Some(key) = message.policy.coalesce_key.clone() {
            if let Some(position) = positions.insert(key, result.len())
                && let Some(replaced) = result.get_mut(position)
            {
                *replaced = None;
            }
        }
        result.push(Some(message));
    }
    result.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests;
