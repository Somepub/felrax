//! Configuration types for Felrax and TAK server connections.

use crate::{
    group::{Group, MemberRole, MemberStatus},
    map::LocalMapCheckpointStore,
    network::{
        bus::{NetworkBus, ServerConnectionState, ServerReplayDiagnostics},
        monitor::NetworkIngressSource,
    },
    profile::{DEVICE_AUTH_SECONDS, FelraxServer, LocalProfile, ProfileHandle},
    time::now_ts,
};
use felrax_network_engine::{
    proto::message::{Envelope as TransportEnvelope, ReplayCache, envelope},
    transport::{
        REPLAY_CACHE_SCHEMA_VERSION, TransportConfig, replay_cache_is_current,
        sync_history_streaming_with_config, sync_retained_state_history_streaming_with_config,
    },
};
use felrax_network_plugin::{DeliverySource, HistorySyncStats, NetworkRuntime, RuntimeSink};
use parking_lot::Mutex;
use prost::Message as _;
use sha2::{Digest, Sha256};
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
        replay_cache_enabled: bool,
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
                        replay_cache_enabled,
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

#[derive(Clone, PartialEq)]
struct ServerAccess {
    group_ids: Vec<Vec<u8>>,
    group_access_tokens: Vec<Vec<u8>>,
    replay_group_state: Vec<u8>,
    device_signing_public_key: Vec<u8>,
    device_auth: Vec<u8>,
}

struct ActiveServer {
    config: FelraxServer,
    access: ServerAccess,
    runtime: NetworkRuntime,
    transport_id: u64,
    outbound_stop: Arc<AtomicBool>,
    outbound_thread: JoinHandle<()>,
    route_history_task: tokio::task::JoinHandle<()>,
    archive_task: tokio::task::JoinHandle<()>,
}

async fn run_manager(
    profile: ProfileHandle,
    network: Arc<NetworkBus>,
    checkpoint_store: Option<LocalMapCheckpointStore>,
    replay_cache_enabled: bool,
    stop: Arc<AtomicBool>,
) {
    let mut active = HashMap::<String, ActiveServer>::new();
    let mut replay_reset_generation = network.server_history_reset_generation();
    let mut device_auth = Vec::new();
    let mut device_auth_expires_at = 0_u64;
    while !stop.load(Ordering::SeqCst) {
        let requested_reset_generation = network.server_history_reset_generation();
        if requested_reset_generation != replay_reset_generation {
            replay_reset_generation = requested_reset_generation;
            for (_, server) in active.drain() {
                stop_server(server, &network);
            }
            network.clear_pending_server_checkpoints();
            if let Some(store) = &checkpoint_store {
                store.clear_replay_checkpoints();
            }
            log::info!("Restarting Felrax server clients from history cursor zero");
        }

        let now = now_ts().seconds.max(0) as u64;
        if device_auth_expires_at < now.saturating_add(DEVICE_AUTH_SECONDS / 2) {
            device_auth_expires_at = now.saturating_add(DEVICE_AUTH_SECONDS);
            device_auth = profile.read().identity.device_auth(device_auth_expires_at);
        }
        let (configured, access) = {
            let profile = profile.read();
            let mut group_ids = profile
                .groups
                .active_receive_groups()
                .into_iter()
                .map(|group_id| group_id.to_be_bytes().to_vec())
                .collect::<Vec<_>>();
            group_ids.sort();
            let group_access_tokens = profile
                .groups
                .entries
                .values()
                .filter(|group| group.enabled)
                .map(|group| {
                    let token = group
                        .shared_key()
                        .map(|key| key.access_token(group.id))
                        .unwrap_or_default();
                    (group.id.to_be_bytes().to_vec(), token)
                })
                .collect::<HashMap<_, _>>();
            let group_access_tokens = group_ids
                .iter()
                .map(|group_id| {
                    group_access_tokens
                        .get(group_id)
                        .cloned()
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>();
            let replay_group_state = replay_group_state(&profile, &group_ids);
            (
                profile.settings.felrax_servers.clone(),
                ServerAccess {
                    group_ids,
                    group_access_tokens,
                    replay_group_state,
                    device_signing_public_key: profile.identity.signing_public_key().to_vec(),
                    device_auth: device_auth.clone(),
                },
            )
        };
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
                .is_some_and(|current| current.config != server || current.access != access);
            if restart && let Some(current) = active.remove(&server.id) {
                if current.access.replay_group_state != access.replay_group_state {
                    log::info!(
                        "Restarting Felrax server client with fresh history cursor after group roster change id={}",
                        server.id
                    );
                }
                stop_server(current, &network);
            }
            if active.contains_key(&server.id) {
                continue;
            }
            network.update_server_connection(server.id.clone(), ServerConnectionState::Connecting);
            match start_server(
                server.clone(),
                network.clone(),
                checkpoint_store.clone(),
                replay_cache_enabled,
                access.clone(),
            )
            .await
            {
                Ok(worker) => {
                    active.insert(server.id.clone(), worker);
                }
                Err(error) => {
                    network.update_server_connection(
                        server.id.clone(),
                        ServerConnectionState::Disconnected,
                    );
                    log::warn!(
                        "Felrax server client start failed id={} endpoint={} error={error:#}",
                        server.id,
                        server.normalized_endpoint()
                    );
                }
            }
        }

        if let Some(store) = checkpoint_store.as_ref().filter(|store| !store.is_ready()) {
            tokio::select! {
                _ = store.wait_until_ready() => {},
                _ = tokio::time::sleep(Duration::from_millis(500)) => {},
            }
        } else {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
    for (_, server) in active {
        stop_server(server, &network);
    }
}

async fn start_server(
    server: FelraxServer,
    network: Arc<NetworkBus>,
    checkpoint_store: Option<LocalMapCheckpointStore>,
    replay_cache_enabled: bool,
    access: ServerAccess,
) -> anyhow::Result<ActiveServer> {
    let transport_id = transport_id(&server.id);
    let checkpoint_scope = replay_checkpoint_scope(
        &server,
        &access.group_ids,
        &access.replay_group_state,
        &access.device_signing_public_key,
    );
    let archive_checkpoint_key = format!("{}::chat-archive", checkpoint_scope);
    let route_checkpoint_key = format!("{}::route-history", checkpoint_scope);
    network.clear_server_checkpoints(&server.id);
    if let Some(store) = &checkpoint_store {
        store.retain_server_replay_checkpoints(
            &server.id,
            &[
                checkpoint_scope.clone(),
                route_checkpoint_key.clone(),
                archive_checkpoint_key.clone(),
            ],
        );
    }
    network.register_server_replay(server.id.clone());
    let outbound = network.register_transport(transport_id);
    let sink = Arc::new(ServerSink {
        id: server.id.clone(),
        checkpoint_scope: checkpoint_scope.clone(),
        network: network.clone(),
        replay_cache_enabled,
    });
    let initial_cache = replay_cache_enabled
        .then(|| {
            checkpoint_store.as_ref().and_then(|store| {
                store.load(&checkpoint_scope).and_then(|bytes| {
                    match ReplayCache::decode(bytes.as_slice()) {
                        Ok(cache) if replay_cache_is_current(&cache) => Some(cache),
                        Ok(cache) => {
                            log::info!(
                                "Ignoring stale map-bound replay checkpoint id={} schema={} expected_current={}",
                                server.id,
                                cache.discovery_schema_version,
                                REPLAY_CACHE_SCHEMA_VERSION
                            );
                            None
                        }
                        Err(error) => {
                            log::warn!(
                                "Ignoring invalid map-bound replay checkpoint id={} error={error}",
                                server.id
                            );
                            None
                        }
                    }
                })
            })
        })
        .flatten();
    let archive_initial_cache = replay_cache_enabled
        .then(|| {
            checkpoint_store.as_ref().and_then(|store| {
                store
                    .load(&archive_checkpoint_key)
                    .and_then(|bytes| ReplayCache::decode(bytes.as_slice()).ok())
                    .filter(replay_cache_is_current)
            })
        })
        .flatten();
    let route_initial_cache = replay_cache_enabled
        .then(|| {
            checkpoint_store.as_ref().and_then(|store| {
                store.load(&route_checkpoint_key).and_then(|bytes| {
                    match ReplayCache::decode(bytes.as_slice()) {
                        Ok(cache) if replay_cache_is_current(&cache) => Some(cache),
                        Ok(_) => None,
                        Err(error) => {
                            log::warn!(
                                "Ignoring invalid route-history checkpoint id={} error={error}",
                                server.id
                            );
                            None
                        }
                    }
                })
            })
        })
        .flatten();
    let config = TransportConfig::new(server.normalized_endpoint())
        .with_group_filter(
            access.group_ids.clone(),
            access.device_signing_public_key.clone(),
        )
        .with_access_proofs(
            access.group_access_tokens.clone(),
            access.device_auth.clone(),
        );
    let route_config = config.clone();
    let runtime = match NetworkRuntime::start_with_config_and_cache(
        config,
        None,
        initial_cache,
        sink.clone(),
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
    let archive_sink = sink.clone();
    let archive_config = route_config.clone();
    let archive_network = network.clone();
    let archive_server_id = server.id.clone();
    let archive_task = tokio::spawn(async move {
        while !archive_network.chat_history_requested() {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        while archive_network.replay_status().active {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let mut retry_delay = Duration::from_secs(1);
        loop {
            let result = sync_history_streaming_with_config(
                &archive_config,
                archive_initial_cache.clone(),
                |_scanned, _total| {},
                |batch, _cached| {
                    for envelope in batch {
                        if matches!(envelope.body.as_ref(), Some(envelope::Body::Discovery(_))) {
                            continue;
                        }
                        if !archive_sink.deliver(envelope, DeliverySource::Archive) {
                            return false;
                        }
                    }
                    true
                },
            )
            .await;
            match result {
                Ok(sync) => {
                    archive_network.stage_server_checkpoint(
                        archive_checkpoint_key.clone(),
                        sync.cache.encode_to_vec(),
                    );
                    log::info!(
                        "Felrax chat archive catch-up complete id={} scanned={} cursor={}",
                        archive_server_id,
                        sync.scanned,
                        sync.cache.cursor
                    );
                    break;
                }
                Err(error) => {
                    log::warn!(
                        "Felrax chat archive catch-up failed id={} retry_in={:?} error={error:#}",
                        archive_server_id,
                        retry_delay
                    );
                    tokio::time::sleep(retry_delay).await;
                    retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
                }
            }
        }
    });
    let route_sink = sink.clone();
    let route_server_id = server.id.clone();
    let route_network = network.clone();
    let route_history_task = tokio::spawn(async move {
        route_network.route_history_worker_started();
        log::debug!(
            "Felrax route history backfill deferred until Track History is opened id={route_server_id}"
        );
        while !route_network.route_history_requested() {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        while route_network.replay_status().active {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let route_start_cursor = route_initial_cache
            .as_ref()
            .map(|cache| cache.cursor)
            .unwrap_or_default();
        log::info!(
            "Felrax route history backfill started id={} cursor={route_start_cursor}",
            route_server_id
        );
        let mut retry_delay = Duration::from_secs(1);
        loop {
            route_network.route_history_attempt_started();
            let progress_network = route_network.clone();
            let progress_server_id = route_server_id.clone();
            let mut last_progress_at = std::time::Instant::now();
            let mut last_progress_scanned = 0usize;
            let result = sync_retained_state_history_streaming_with_config(
                &route_config,
                route_initial_cache.clone(),
                move |scanned, total| {
                    if scanned.saturating_sub(last_progress_scanned) < 5_000
                        && last_progress_at.elapsed() < Duration::from_secs(1)
                    {
                        return;
                    }
                    last_progress_scanned = scanned;
                    last_progress_at = std::time::Instant::now();
                    progress_network.report_route_history_progress(scanned, total);
                    log::debug!(
                        "Felrax route history backfill progress id={} scanned={} total={}",
                        progress_server_id,
                        scanned,
                        total
                    );
                },
                |batch, _cached| {
                    for envelope in batch {
                        if matches!(envelope.body.as_ref(), Some(envelope::Body::Discovery(_))) {
                            continue;
                        }
                        if !route_sink.deliver(envelope, DeliverySource::RouteHistory) {
                            return false;
                        }
                    }
                    true
                },
            )
            .await;
            match result {
                Ok(sync) => {
                    route_network.update_server_replay(
                        route_server_id.clone(),
                        ServerReplayDiagnostics {
                            scanned: sync.scanned as u64,
                            total: sync.total,
                            server_total: sync.server_total,
                            cursor: sync.cache.cursor,
                            cached_delivered: sync.cached_delivered,
                            replay_delivered: sync.replay_delivered,
                            filtered: 0,
                            decrypt_failed: 0,
                        },
                    );
                    route_network.stage_server_checkpoint(
                        route_checkpoint_key.clone(),
                        sync.cache.encode_to_vec(),
                    );
                    log::info!(
                        "Felrax route history backfill complete id={} scanned={} cursor={} server_total={}",
                        route_server_id,
                        sync.scanned,
                        sync.cache.cursor,
                        sync.server_total,
                    );
                    break;
                }
                Err(error) => {
                    let error_text = format!("{error:#}");
                    route_network.route_history_attempt_failed(error_text.clone());
                    log::warn!(
                        "Felrax route history backfill failed id={} retry_in={:?} error={}",
                        route_server_id,
                        retry_delay,
                        error_text
                    );
                    tokio::time::sleep(retry_delay).await;
                    retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
                }
            }
        }
        route_network.route_history_worker_finished();
    });
    let outbound_runtime = runtime.clone();
    let outbound_stop = Arc::new(AtomicBool::new(false));
    let thread_stop = outbound_stop.clone();
    let id = server.id.clone();
    let outbound_groups = access
        .group_ids
        .iter()
        .cloned()
        .collect::<std::collections::HashSet<_>>();
    let outbound_thread = match thread::Builder::new()
        .name(format!("felrax-server-client-out-{id}"))
        .spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match outbound.recv_timeout(Duration::from_millis(250)) {
                    Ok(bytes) => match TransportEnvelope::decode(bytes.as_slice()) {
                        Ok(envelope)
                            if envelope.group_id.is_empty()
                                || outbound_groups.contains(&envelope.group_id) =>
                        {
                            outbound_runtime.send(envelope)
                        }
                        Ok(_) => {}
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
        }) {
        Ok(thread) => thread,
        Err(error) => {
            network.route_history_worker_finished();
            route_history_task.abort();
            archive_task.abort();
            network.unregister_transport(transport_id);
            runtime.host_unavailable();
            runtime.stop();
            return Err(error.into());
        }
    };
    log::info!(
        "Felrax server client enabled id={} endpoint={}",
        server.id,
        server.normalized_endpoint()
    );
    Ok(ActiveServer {
        config: server,
        access,
        runtime,
        transport_id,
        outbound_stop,
        outbound_thread,
        route_history_task,
        archive_task,
    })
}

fn stop_server(server: ActiveServer, network: &NetworkBus) {
    log::info!("Felrax server client stopping id={}", server.config.id);
    server.outbound_stop.store(true, Ordering::SeqCst);
    network.unregister_transport(server.transport_id);
    server.runtime.host_unavailable();
    server.runtime.stop();
    network.route_history_worker_finished();
    server.route_history_task.abort();
    server.archive_task.abort();
    let _ = server.outbound_thread.join();
}

struct ServerSink {
    id: String,
    checkpoint_scope: String,
    network: Arc<NetworkBus>,
    replay_cache_enabled: bool,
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
                DeliverySource::RouteHistory => NetworkIngressSource::RouteHistory,
                DeliverySource::Snapshot => NetworkIngressSource::Snapshot,
                DeliverySource::Archive => NetworkIngressSource::Archive,
            },
        );
        TransportEnvelope::decode(response.as_slice())
            .ok()
            .and_then(|response| response.body)
            .is_some_and(|body| matches!(body, envelope::Body::Ack(ack) if ack.ok))
    }

    fn history_sync_complete(&self, stats: HistorySyncStats, cache: ReplayCache) {
        if self.replay_cache_enabled {
            self.network
                .stage_server_checkpoint(self.checkpoint_scope.clone(), cache.encode_to_vec());
        }
        let diagnostics = ServerReplayDiagnostics {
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
        self.network
            .update_server_connection(self.id.clone(), ServerConnectionState::Connected);
        log::info!(
            "Felrax server client connected id={} generation={generation}",
            self.id
        );
    }

    fn stream_disconnected(&self, generation: u64) {
        self.network
            .update_server_connection(self.id.clone(), ServerConnectionState::Reconnecting);
        log::warn!(
            "Felrax server client disconnected id={} generation={generation}",
            self.id
        );
    }
}

fn replay_checkpoint_scope(
    server: &FelraxServer,
    group_ids: &[Vec<u8>],
    replay_group_state: &[u8],
    device_signing_public_key: &[u8],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(server.normalized_endpoint().as_bytes());
    hasher.update((group_ids.len() as u64).to_be_bytes());
    for group_id in group_ids {
        hasher.update((group_id.len() as u64).to_be_bytes());
        hasher.update(group_id);
    }
    hasher.update((replay_group_state.len() as u64).to_be_bytes());
    hasher.update(replay_group_state);
    hasher.update((device_signing_public_key.len() as u64).to_be_bytes());
    hasher.update(device_signing_public_key);
    let digest = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{}::filter-{digest}", server.id)
}

fn replay_group_state(profile: &LocalProfile, group_ids: &[Vec<u8>]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    for encoded_group_id in group_ids {
        let Ok(group_id) = <[u8; 16]>::try_from(encoded_group_id.as_slice()) else {
            continue;
        };
        let group_id = u128::from_be_bytes(group_id);
        let Some(group) = profile
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
        else {
            continue;
        };
        hash_group_replay_state(&mut hasher, group);
    }
    hasher.finalize().to_vec()
}

fn hash_group_replay_state(hasher: &mut Sha256, group: &Group) {
    hasher.update(group.id.to_be_bytes());
    hasher.update((group.owner_device_id.len() as u64).to_be_bytes());
    hasher.update(group.owner_device_id.as_bytes());
    hasher.update(group.key_epoch.to_be_bytes());
    hasher.update(group.protocol.code().to_be_bytes());
    if let Some(key) = group.shared_key() {
        hasher.update([1]);
        hasher.update(key.id());
    } else {
        hasher.update([0]);
    }
    for member in group.members.values() {
        hasher.update((member.device_id.len() as u64).to_be_bytes());
        hasher.update(member.device_id.as_bytes());
        hasher.update(member.signing_public_key);
        hasher.update(member.encryption_public_key);
        hasher.update(member.joined_at.to_be_bytes());
        hasher.update([match member.role {
            MemberRole::Owner => 0,
            MemberRole::Admin => 1,
            MemberRole::Member => 2,
            MemberRole::Observer => 3,
        }]);
        hasher.update([match member.status {
            MemberStatus::Pending => 0,
            MemberStatus::Active => 1,
            MemberStatus::Revoked => 2,
        }]);
    }
}

fn transport_id(id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    "felrax-server".hash(&mut hasher);
    id.hash(&mut hasher);
    hasher.finish()
}
