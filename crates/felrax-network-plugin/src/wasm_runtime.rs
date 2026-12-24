use super::{DeliverySource, HistorySyncStats, RuntimeSink, spawn_task, wait_history_retry};
use felrax_network_engine::{
    proto::message::{Ack, Envelope, ReplayCache, ReplayStatus, Version, envelope},
    transport::{self, ReplayCacheStore, TransportClient},
};
use prost::Message as _;
use std::{collections::VecDeque, sync::Arc};
use tokio::sync::mpsc;
use wasm_bindgen::JsValue;

/// Drives stream connection, history replay, and live delivery in a browser.
#[derive(Clone)]
pub struct NetworkRuntime {
    commands: mpsc::UnboundedSender<Command>,
    transport: Arc<TransportClient>,
}

enum Command {
    HostAvailable,
    HostUnavailable,
    RefreshHistory {
        checkpoint_scope: String,
        cache: Option<ReplayCache>,
    },
    Inbound(Envelope),
    StreamConnected(u64),
    StreamDisconnected(u64),
    HistoryComplete {
        host_generation: u64,
        stream_generation: u64,
        result: Result<transport::HistoryBatchSync, String>,
    },
    HistoryRetry {
        host_generation: u64,
        stream_generation: u64,
    },
    HistoryProgress {
        host_generation: u64,
        stream_generation: u64,
        scanned: usize,
        total: u64,
    },
    Stop,
}

struct State {
    host_available: bool,
    stream_generation: u64,
    synced: Option<(u64, u64)>,
    host_generation: u64,
    history_syncing: bool,
    history_retry_pending: bool,
    pending_live: VecDeque<Envelope>,
    live_overflowed: bool,
    replay_cache: Option<ReplayCache>,
}

impl NetworkRuntime {
    /// Start the browser network runtime with an optional saved replay cache.
    pub async fn start(
        transport: JsValue,
        replay_cache_store: Option<ReplayCacheStore>,
        sink: Arc<dyn RuntimeSink>,
    ) -> anyhow::Result<Self> {
        Self::start_with_cache(transport, replay_cache_store, None, sink).await
    }

    /// Start with an optional replay cache already loaded by the host.
    pub async fn start_with_cache(
        transport: JsValue,
        replay_cache_store: Option<ReplayCacheStore>,
        initial_cache: Option<ReplayCache>,
        sink: Arc<dyn RuntimeSink>,
    ) -> anyhow::Result<Self> {
        let (commands, mut receiver) = mpsc::unbounded_channel();
        let transport = TransportClient::start(&transport)?;
        let actor_transport = transport.clone();
        let cache =
            initial_cache.or_else(|| replay_cache_store.as_ref().and_then(ReplayCacheStore::load));
        let actor_commands = commands.clone();
        spawn_task(async move {
            let transport = actor_transport;
            let mut state = State {
                host_available: false,
                stream_generation: 0,
                synced: None,
                host_generation: 0,
                history_syncing: false,
                history_retry_pending: false,
                pending_live: VecDeque::new(),
                live_overflowed: false,
                replay_cache: cache,
            };
            while let Some(command) = receiver.recv().await {
                match command {
                    Command::HostAvailable => {
                        if !state.host_available {
                            state.host_available = true;
                            state.host_generation = state.host_generation.saturating_add(1);
                        }
                        start_history_if_ready(
                            &mut state,
                            &transport,
                            &replay_cache_store,
                            &sink,
                            &actor_commands,
                        );
                    }
                    Command::HostUnavailable => {
                        if state.host_available {
                            state.host_available = false;
                            state.host_generation = state.host_generation.saturating_add(1);
                            state.synced = None;
                            state.history_syncing = false;
                            state.history_retry_pending = false;
                            state.pending_live.clear();
                            state.live_overflowed = false;
                        }
                    }
                    Command::RefreshHistory {
                        checkpoint_scope,
                        cache,
                    } => {
                        state.host_generation = state.host_generation.saturating_add(1);
                        state.synced = None;
                        state.history_retry_pending = false;
                        state.replay_cache = cache;
                        sink.replay_checkpoint_scope_changed(&checkpoint_scope);
                        start_history_if_ready(
                            &mut state,
                            &transport,
                            &replay_cache_store,
                            &sink,
                            &actor_commands,
                        );
                    }
                    Command::Inbound(envelope) => {
                        let pending_flushed = flush_live(&mut state, &sink);
                        if pending_flushed
                            && !sink.deliver(envelope.clone(), DeliverySource::Stream)
                        {
                            log::warn!(
                                "browser network rejected a live envelope; retaining it and starting history catch-up"
                            );
                            queue_pending_live(&mut state, envelope);
                            let host_generation = state.host_generation;
                            let stream_generation = state.stream_generation;
                            schedule_history_retry(
                                &mut state,
                                &actor_commands,
                                host_generation,
                                stream_generation,
                            );
                        } else if !pending_flushed {
                            queue_pending_live(&mut state, envelope);
                        }
                    }
                    Command::StreamConnected(generation) => {
                        state.stream_generation = generation;
                        sink.stream_connected(generation);
                        start_history_if_ready(
                            &mut state,
                            &transport,
                            &replay_cache_store,
                            &sink,
                            &actor_commands,
                        );
                    }
                    Command::StreamDisconnected(generation) => {
                        if state.stream_generation == generation {
                            state.stream_generation = 0;
                            state.history_syncing = false;
                            state.history_retry_pending = false;
                            state.synced = None;
                            state.pending_live.clear();
                            state.live_overflowed = false;
                        }
                        sink.stream_disconnected(generation);
                    }
                    Command::HistoryRetry {
                        host_generation,
                        stream_generation,
                    } if state.host_available
                        && state.host_generation == host_generation
                        && state.stream_generation == stream_generation
                        && state.history_retry_pending =>
                    {
                        state.history_retry_pending = false;
                        start_history_if_ready(
                            &mut state,
                            &transport,
                            &replay_cache_store,
                            &sink,
                            &actor_commands,
                        );
                    }
                    Command::HistoryRetry { .. } => {}
                    Command::HistoryComplete {
                        host_generation,
                        stream_generation,
                        result,
                    } => {
                        if !state.history_syncing {
                            continue;
                        }
                        if state.host_generation != host_generation
                            || state.stream_generation != stream_generation
                        {
                            log::info!(
                                "discarding stale history sync (host={host_generation} stream={stream_generation}, now host={} stream={})",
                                state.host_generation,
                                state.stream_generation
                            );
                            state.history_syncing = false;
                            start_history_if_ready(
                                &mut state,
                                &transport,
                                &replay_cache_store,
                                &sink,
                                &actor_commands,
                            );
                            continue;
                        }
                        match result {
                            Ok(sync) => {
                                let stats = HistorySyncStats {
                                    scanned: sync.scanned as u64,
                                    total: sync.total,
                                    cursor: sync.cache.cursor,
                                    cached_delivered: sync.cached_delivered,
                                    replay_delivered: sync.replay_delivered,
                                    filtered: (sync.scanned as u64)
                                        .saturating_sub(sync.cached_delivered)
                                        .saturating_sub(sync.replay_delivered),
                                    server_total: sync.server_total,
                                };
                                let accepted = sink.deliver(
                                    replay_status(
                                        false,
                                        sync.scanned,
                                        sync.total,
                                        sync.server_total,
                                    ),
                                    DeliverySource::Control,
                                );
                                if !accepted {
                                    log::warn!(
                                        "network history delivery was rejected; keeping previous replay cursor and retrying"
                                    );
                                    state.history_syncing = false;
                                    state.history_retry_pending = true;
                                    state.synced = None;
                                    let retry_commands = actor_commands.clone();
                                    spawn_task(async move {
                                        wait_history_retry().await;
                                        let _ = retry_commands.send(Command::HistoryRetry {
                                            host_generation,
                                            stream_generation,
                                        });
                                    });
                                    continue;
                                }
                                sink.history_sync_complete(stats, sync.cache.clone());
                                if let Some(store) = &replay_cache_store {
                                    store.save(&sync.cache);
                                }
                                state.replay_cache = Some(sync.cache);
                                log::info!(
                                    "network history sync complete: {} message(s)",
                                    sync.scanned
                                );
                            }
                            Err(error) => {
                                log::warn!("network history sync failed: {error}");
                                sink.deliver(replay_status(true, 0, 0, 0), DeliverySource::Control);
                                state.history_syncing = false;
                                state.history_retry_pending = true;
                                state.synced = None;
                                let retry_commands = actor_commands.clone();
                                spawn_task(async move {
                                    wait_history_retry().await;
                                    let _ = retry_commands.send(Command::HistoryRetry {
                                        host_generation,
                                        stream_generation,
                                    });
                                });
                                continue;
                            }
                        }
                        state.history_syncing = false;
                        if state.live_overflowed {
                            state.pending_live.clear();
                            state.live_overflowed = false;
                            state.history_retry_pending = true;
                            state.synced = None;
                            let retry_commands = actor_commands.clone();
                            spawn_task(async move {
                                wait_history_retry().await;
                                let _ = retry_commands.send(Command::HistoryRetry {
                                    host_generation,
                                    stream_generation,
                                });
                            });
                        } else {
                            if !flush_live(&mut state, &sink) {
                                schedule_history_retry(
                                    &mut state,
                                    &actor_commands,
                                    host_generation,
                                    stream_generation,
                                );
                            }
                        }
                    }
                    Command::HistoryProgress {
                        host_generation,
                        stream_generation,
                        scanned,
                        total,
                    } if state.history_syncing
                        && state.host_generation == host_generation
                        && state.stream_generation == stream_generation =>
                    {
                        sink.deliver(
                            replay_status(true, scanned, total, 0),
                            DeliverySource::Control,
                        );
                    }
                    Command::HistoryProgress { .. } => {}
                    Command::Stop => break,
                }
            }
            transport.stop();
        });
        Ok(Self {
            commands,
            transport,
        })
    }

    pub fn host_available(&self) {
        let _ = self.commands.send(Command::HostAvailable);
    }

    pub fn host_unavailable(&self) {
        let _ = self.commands.send(Command::HostUnavailable);
    }

    /// Re-run retained history with the current group visibility and cache.
    pub fn refresh_history(&self, checkpoint_scope: String, cache: Option<ReplayCache>) {
        let _ = self.commands.send(Command::RefreshHistory {
            checkpoint_scope,
            cache,
        });
    }

    /// Send one envelope without blocking inbound delivery or history.
    pub async fn publish(&self, envelope: &Envelope) -> anyhow::Result<Option<Ack>> {
        self.transport.send(envelope).await
    }

    pub fn deliver_inbound_bytes(&self, bytes: &[u8]) {
        if let Ok(envelope) = Envelope::decode(bytes) {
            let _ = self.commands.send(Command::Inbound(envelope));
        }
    }

    pub fn notify_connected(&self, generation: u64) {
        let _ = self.commands.send(Command::StreamConnected(generation));
    }

    pub fn notify_disconnected(&self, generation: u64) {
        let _ = self.commands.send(Command::StreamDisconnected(generation));
    }

    pub fn stop(&self) {
        let _ = self.commands.send(Command::Stop);
    }
}

fn start_history_if_ready(
    state: &mut State,
    transport: &Arc<TransportClient>,
    cache_store: &Option<ReplayCacheStore>,
    sink: &Arc<dyn RuntimeSink>,
    commands: &mpsc::UnboundedSender<Command>,
) {
    if !state.host_available || state.stream_generation == 0 || state.history_syncing {
        return;
    }
    let pair = (state.host_generation, state.stream_generation);
    if state.synced == Some(pair) {
        return;
    }
    state.synced = Some(pair);
    state.history_syncing = true;
    state.history_retry_pending = false;
    sink.deliver(replay_status(true, 0, 0, 0), DeliverySource::Control);
    let cached = state.replay_cache.clone();
    let commands = commands.clone();
    let host_generation = state.host_generation;
    let stream_generation = state.stream_generation;
    let _ = cache_store;
    let transport = transport.clone();
    let batch_sink = sink.clone();
    spawn_task(async move {
        let progress_commands = commands.clone();
        let result = transport::sync_map_state_streaming(
            &transport,
            cached,
            move |scanned, total| {
                let _ = progress_commands.send(Command::HistoryProgress {
                    host_generation,
                    stream_generation,
                    scanned,
                    total,
                });
            },
            move |envelopes, cached, snapshot| {
                batch_sink.deliver_batch(
                    envelopes,
                    if cached {
                        DeliverySource::Cache
                    } else if snapshot {
                        DeliverySource::Snapshot
                    } else {
                        DeliverySource::History
                    },
                )
            },
        )
        .await
        .map_err(|error| format!("{error:#}"));
        let _ = commands.send(Command::HistoryComplete {
            host_generation,
            stream_generation,
            result,
        });
    });
}

fn queue_pending_live(state: &mut State, envelope: Envelope) {
    if state.pending_live.len() >= super::PENDING_LIVE_CAPACITY {
        if !state.live_overflowed {
            log::warn!(
                "browser live backlog reached {}; history replay will recover the overflow",
                super::PENDING_LIVE_CAPACITY
            );
        }
        state.pending_live.pop_front();
        state.live_overflowed = true;
    }
    state.pending_live.push_back(envelope);
}

fn schedule_history_retry(
    state: &mut State,
    commands: &mpsc::UnboundedSender<Command>,
    host_generation: u64,
    stream_generation: u64,
) {
    state.synced = None;
    state.history_retry_pending = true;
    let retry_commands = commands.clone();
    spawn_task(async move {
        wait_history_retry().await;
        let _ = retry_commands.send(Command::HistoryRetry {
            host_generation,
            stream_generation,
        });
    });
}

fn flush_live(state: &mut State, sink: &Arc<dyn RuntimeSink>) -> bool {
    while let Some(envelope) = state.pending_live.pop_front() {
        if !sink.deliver(envelope.clone(), DeliverySource::Stream) {
            state.pending_live.push_front(envelope);
            log::warn!(
                "browser live backlog delivery was rejected; retaining it for history retry"
            );
            return false;
        }
    }
    true
}

fn replay_status(active: bool, scanned: usize, total: u64, server_total: u64) -> Envelope {
    Envelope {
        version: Version::Version1 as i32,
        transport_uid: wasm_transport_uid(),
        group_id: vec![0; 16],
        body: Some(envelope::Body::ReplayStatus(ReplayStatus {
            active,
            scanned: scanned as u64,
            total,
            server_total,
        })),
    }
}

fn wasm_transport_uid() -> Vec<u8> {
    (0..16)
        .map(|_| (js_sys::Math::random() * 256.0) as u8)
        .collect()
}
