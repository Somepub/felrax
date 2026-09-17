use crate::{
    map::LocalMapCheckpointStore,
    network::{bus::NetworkBus, monitor::NetworkIngressSource},
    profile::{FelraxServer, ProfileHandle},
};
use felrax_network_engine::{
    proto::message::{Envelope as TransportEnvelope, ReplayCache, envelope},
    transport::TransportConfig,
};
use felrax_network_plugin::{DeliverySource, HistorySyncStats, NetworkRuntime, RuntimeSink};
use parking_lot::Mutex;
use prost::Message as _;
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub struct FelraxServerManager {
    stop: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl FelraxServerManager {
    pub fn start(
        profile: ProfileHandle,
        network: Arc<NetworkBus>,
        checkpoint_store: Option<LocalMapCheckpointStore>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let thread = thread::Builder::new()
            .name("felrax-server-clients".to_owned())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build();
                match runtime {
                    Ok(runtime) => runtime.block_on(run_manager(
                        profile,
                        network,
                        checkpoint_store,
                        worker_stop,
                    )),
                    Err(error) => log::error!("Felrax server client runtime failed: {error}"),
                }
            })
            .expect("failed to start Felrax server client manager");
        Self {
            stop,
            thread: Mutex::new(Some(thread)),
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.lock().take() {
            let _ = thread.join();
        }
    }
}

impl Drop for FelraxServerManager {
    fn drop(&mut self) {
        self.stop();
    }
}

struct ActiveServer {
    config: FelraxServer,
    runtime: NetworkRuntime,
    transport_id: u64,
    outbound_stop: Arc<AtomicBool>,
    outbound_thread: JoinHandle<()>,
}

async fn run_manager(
    profile: ProfileHandle,
    network: Arc<NetworkBus>,
    checkpoint_store: Option<LocalMapCheckpointStore>,
    stop: Arc<AtomicBool>,
) {
    let mut active = HashMap::<String, ActiveServer>::new();
    while !stop.load(Ordering::SeqCst) {
        let configured = profile.read().settings.felrax_servers.clone();
        let configured_ids = configured
            .iter()
            .filter(|server| server.enabled)
            .map(|server| server.id.clone())
            .collect::<std::collections::HashSet<_>>();

        let stale = active
            .keys()
            .filter(|id| !configured_ids.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        for id in stale {
            if let Some(server) = active.remove(&id) {
                stop_server(server, &network);
            }
        }

        for server in configured.into_iter().filter(|server| server.enabled) {
            if checkpoint_store
                .as_ref()
                .is_some_and(|store| !store.is_ready())
            {
                continue;
            }
            let restart = active
                .get(&server.id)
                .is_some_and(|current| current.config != server);
            if restart && let Some(current) = active.remove(&server.id) {
                stop_server(current, &network);
            }
            if active.contains_key(&server.id) {
                continue;
            }
            match start_server(server.clone(), network.clone(), checkpoint_store.clone()).await {
                Ok(worker) => {
                    active.insert(server.id.clone(), worker);
                }
                Err(error) => {
                    log::warn!(
                        "Felrax server client start failed id={} endpoint={} error={error:#}",
                        server.id,
                        server.normalized_endpoint()
                    );
                }
            }
        }

        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    for (_, server) in active {
        stop_server(server, &network);
    }
}

async fn start_server(
    server: FelraxServer,
    network: Arc<NetworkBus>,
    checkpoint_store: Option<LocalMapCheckpointStore>,
) -> anyhow::Result<ActiveServer> {
    let transport_id = transport_id(&server.id);
    network.register_server_replay(server.id.clone());
    let outbound = network.register_transport(transport_id);
    let sink = Arc::new(ServerSink {
        id: server.id.clone(),
        network: network.clone(),
    });
    let initial_cache = checkpoint_store
        .as_ref()
        .and_then(|store| store.load(&server.id))
        .and_then(|bytes| match ReplayCache::decode(bytes.as_slice()) {
            Ok(cache) => Some(cache),
            Err(error) => {
                log::warn!(
                    "Ignoring invalid map-bound replay checkpoint id={} error={error}",
                    server.id
                );
                None
            }
        });
    let config = TransportConfig::new(server.normalized_endpoint())
        .with_access_token(server.access_token.clone())
        .with_subscription_token(server.subscription_token.clone());
    let runtime = match NetworkRuntime::start_with_config_and_cache(
        config,
        None,
        initial_cache,
        sink,
    )
    .await
    {
        Ok(runtime) => runtime,
        Err(error) => {
            network.unregister_transport(transport_id);
            return Err(error);
        }
    };
    runtime.host_available();
    let outbound_runtime = runtime.clone();
    let outbound_stop = Arc::new(AtomicBool::new(false));
    let thread_stop = outbound_stop.clone();
    let id = server.id.clone();
    let outbound_thread = thread::Builder::new()
        .name(format!("felrax-server-client-out-{id}"))
        .spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match outbound.recv_timeout(Duration::from_millis(250)) {
                    Ok(bytes) => match TransportEnvelope::decode(bytes.as_slice()) {
                        Ok(envelope) => outbound_runtime.send(envelope),
                        Err(error) => {
                            log::warn!(
                                "Felrax server client outbound decode failed id={id}: {error}"
                            )
                        }
                    },
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                }
            }
        })?;
    log::info!(
        "Felrax server client enabled id={} endpoint={}",
        server.id,
        server.normalized_endpoint()
    );
    Ok(ActiveServer {
        config: server,
        runtime,
        transport_id,
        outbound_stop,
        outbound_thread,
    })
}

fn stop_server(server: ActiveServer, network: &NetworkBus) {
    log::info!("Felrax server client stopping id={}", server.config.id);
    server.outbound_stop.store(true, Ordering::SeqCst);
    network.unregister_transport(server.transport_id);
    server.runtime.host_unavailable();
    server.runtime.stop();
    let _ = server.outbound_thread.join();
}

struct ServerSink {
    id: String,
    network: Arc<NetworkBus>,
}

impl RuntimeSink for ServerSink {
    fn deliver(&self, envelope: TransportEnvelope, source: DeliverySource) -> bool {
        let response = self.network.receive_server_bytes(
            self.id.clone(),
            &envelope.encode_to_vec(),
            match source {
                DeliverySource::Stream => NetworkIngressSource::Stream,
                DeliverySource::History => NetworkIngressSource::History,
                DeliverySource::Cache => NetworkIngressSource::Cache,
                DeliverySource::Control => NetworkIngressSource::Control,
            },
        );
        TransportEnvelope::decode(response.as_slice())
            .ok()
            .and_then(|response| response.body)
            .is_some_and(|body| matches!(body, envelope::Body::Ack(ack) if ack.ok))
    }

    fn history_sync_complete(&self, stats: HistorySyncStats, cache: ReplayCache) {
        self.network
            .stage_server_checkpoint(self.id.clone(), cache.encode_to_vec());
        let diagnostics = crate::network::bus::ServerReplayDiagnostics {
            scanned: stats.scanned,
            total: stats.total,
            server_total: stats.server_total,
            cursor: stats.cursor,
            cached_delivered: stats.cached_delivered,
            replay_delivered: stats.replay_delivered,
            filtered: stats.filtered,
            decrypt_failed: self
                .network
                .server_replay_diagnostics(&self.id)
                .map(|value| value.decrypt_failed)
                .unwrap_or_default(),
        };
        self.network
            .update_server_replay(self.id.clone(), diagnostics);
        log::info!(
            "Felrax server client history sync complete id={} scanned={} delivered={} cached={} filtered={} decrypt_failed={} cursor={} total={} server_total={}",
            self.id,
            stats.scanned,
            stats
                .cached_delivered
                .saturating_add(stats.replay_delivered),
            stats.cached_delivered,
            stats.filtered,
            diagnostics.decrypt_failed,
            stats.cursor,
            stats.total,
            stats.server_total,
        );
    }

    fn stream_connected(&self, generation: u64) {
        log::info!(
            "Felrax server client connected id={} generation={generation}",
            self.id
        );
    }

    fn stream_disconnected(&self, generation: u64) {
        log::warn!(
            "Felrax server client disconnected id={} generation={generation}",
            self.id
        );
    }
}

fn transport_id(id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    "felrax-server".hash(&mut hasher);
    id.hash(&mut hasher);
    hasher.finish()
}
