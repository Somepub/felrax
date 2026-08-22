use felrax_network_engine::{
    grpc::{self, GrpcClient, ReplayCacheStore},
    proto::message::{Envelope, ReplayStatus, Version, envelope},
};
use std::{collections::VecDeque, sync::Arc};
use tokio::sync::mpsc;

pub trait RuntimeSink: Send + Sync + 'static {
    fn deliver(&self, envelope: Envelope, source: DeliverySource);
    fn stream_connected(&self, generation: u64);
    fn stream_disconnected(&self, generation: u64);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum DeliverySource {
    Stream = 0,
    History = 1,
    Cache = 2,
    Control = 3,
}

impl DeliverySource {
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::History => "history",
            Self::Cache => "cache",
            Self::Control => "control",
        }
    }
}

#[derive(Clone)]
pub struct NetworkRuntime {
    commands: mpsc::UnboundedSender<Command>,
}

enum Command {
    HostAvailable,
    HostUnavailable,
    Outbound(Envelope),
    Inbound(Envelope),
    StreamConnected(u64),
    StreamDisconnected(u64),
    HistoryComplete {
        host_generation: u64,
        stream_generation: u64,
        result: Result<grpc::HistorySync, String>,
    },
    Stop,
}

struct State {
    host_available: bool,
    stream_generation: u64,
    synced: Option<(u64, u64)>,
    host_generation: u64,
    history_syncing: bool,
    pending_live: VecDeque<Envelope>,
    replay_cache: Option<felrax_network_engine::proto::message::ReplayCache>,
}

impl NetworkRuntime {
    pub async fn start(
        address: impl Into<String>,
        replay_cache_store: Option<ReplayCacheStore>,
        sink: Arc<dyn RuntimeSink>,
    ) -> anyhow::Result<Self> {
        let address = address.into();
        let (commands, mut receiver) = mpsc::unbounded_channel();
        let inbound_commands = commands.clone();
        let connected_commands = commands.clone();
        let disconnected_commands = commands.clone();
        let grpc = GrpcClient::start(
            &address,
            move |envelope| {
                let _ = inbound_commands.send(Command::Inbound(envelope));
            },
            move |generation| {
                let _ = connected_commands.send(Command::StreamConnected(generation));
            },
            move |generation| {
                let _ = disconnected_commands.send(Command::StreamDisconnected(generation));
            },
        )
        .await?;
        let cache = replay_cache_store.as_ref().and_then(ReplayCacheStore::load);
        let actor_commands = commands.clone();
        tokio::spawn(async move {
            let mut state = State {
                host_available: false,
                stream_generation: 0,
                synced: None,
                host_generation: 0,
                history_syncing: false,
                pending_live: VecDeque::new(),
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
                            &address,
                            &replay_cache_store,
                            &sink,
                            &actor_commands,
                        );
                    }
                    Command::HostUnavailable => {
                        state.host_available = false;
                    }
                    Command::Outbound(envelope) => grpc.send(envelope).await,
                    Command::Inbound(envelope) => {
                        if is_discovery(&envelope) {
                            sink.deliver(envelope, DeliverySource::Stream);
                        } else if state.history_syncing {
                            state.pending_live.push_back(envelope);
                        } else {
                            sink.deliver(envelope, DeliverySource::Stream);
                        }
                    }
                    Command::StreamConnected(generation) => {
                        state.stream_generation = generation;
                        sink.stream_connected(generation);
                        start_history_if_ready(
                            &mut state,
                            &address,
                            &replay_cache_store,
                            &sink,
                            &actor_commands,
                        );
                    }
                    Command::StreamDisconnected(generation) => {
                        if state.stream_generation == generation {
                            state.history_syncing = false;
                            flush_live(&mut state, &sink);
                        }
                        sink.stream_disconnected(generation);
                    }
                    Command::HistoryComplete {
                        host_generation,
                        stream_generation,
                        result,
                    } => {
                        if state.host_generation != host_generation
                            || state.stream_generation != stream_generation
                            || !state.history_syncing
                        {
                            continue;
                        }
                        match result {
                            Ok(sync) => {
                                if let Some(store) = &replay_cache_store {
                                    store.save(&sync.cache);
                                }
                                state.replay_cache = Some(sync.cache);
                                for envelope in sync.replay {
                                    sink.deliver(envelope, DeliverySource::History);
                                }
                                sink.deliver(
                                    replay_status(false, sync.scanned),
                                    DeliverySource::Control,
                                );
                                log::info!(
                                    "network history sync complete: {} message(s)",
                                    sync.scanned
                                );
                            }
                            Err(error) => {
                                log::warn!("network history sync failed: {error}");
                                sink.deliver(replay_status(false, 0), DeliverySource::Control);
                            }
                        }
                        state.history_syncing = false;
                        flush_live(&mut state, &sink);
                    }
                    Command::Stop => break,
                }
            }
            grpc.stop();
        });
        Ok(Self { commands })
    }

    pub fn host_available(&self) {
        let _ = self.commands.send(Command::HostAvailable);
    }

    pub fn host_unavailable(&self) {
        let _ = self.commands.send(Command::HostUnavailable);
    }

    pub fn send(&self, envelope: Envelope) {
        let _ = self.commands.send(Command::Outbound(envelope));
    }

    pub fn stop(&self) {
        let _ = self.commands.send(Command::Stop);
    }
}

fn start_history_if_ready(
    state: &mut State,
    address: &str,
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
    sink.deliver(replay_status(true, 0), DeliverySource::Control);
    if let Some(cache) = state.replay_cache.as_ref() {
        for envelope in grpc::ordered_replay(cache.snapshot.clone()) {
            sink.deliver(envelope, DeliverySource::Cache);
        }
    }
    let cached = state.replay_cache.clone();
    let address = address.to_owned();
    let commands = commands.clone();
    let host_generation = state.host_generation;
    let stream_generation = state.stream_generation;
    let _ = cache_store;
    tokio::spawn(async move {
        let result = grpc::sync_history(&address, cached)
            .await
            .map_err(|error| format!("{error:#}"));
        let _ = commands.send(Command::HistoryComplete {
            host_generation,
            stream_generation,
            result,
        });
    });
}

fn flush_live(state: &mut State, sink: &Arc<dyn RuntimeSink>) {
    while let Some(envelope) = state.pending_live.pop_front() {
        sink.deliver(envelope, DeliverySource::Stream);
    }
}

fn is_discovery(envelope: &Envelope) -> bool {
    matches!(envelope.body.as_ref(), Some(envelope::Body::Discovery(_)))
}

fn replay_status(active: bool, scanned: usize) -> Envelope {
    Envelope {
        version: Version::Version1 as i32,
        transport_uid: uuid::Uuid::new_v4().as_bytes().to_vec(),
        group_id: vec![0; 16],
        body: Some(envelope::Body::ReplayStatus(ReplayStatus {
            active,
            scanned: scanned as u64,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_bypasses_history_buffering() {
        let envelope = Envelope {
            version: Version::Version1 as i32,
            transport_uid: vec![1; 16],
            group_id: vec![0; 16],
            body: Some(envelope::Body::Discovery(Default::default())),
        };
        assert!(is_discovery(&envelope));
    }
}
