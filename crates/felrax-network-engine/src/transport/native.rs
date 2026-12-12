//! Native network transport, replay cache, and history synchronization.

use crate::proto::discovery::{DiscoveryPacket, discovery_packet};
use crate::proto::message::{
    Envelope, FetchPage, FetchRequest, ReplayCache, envelope, felrax_bus_client::FelraxBusClient,
};
use crate::transport::{REPLAY_CACHE_SCHEMA_VERSION, TransportCapabilities};
use anyhow::{Context, Result};
use prost::Message as _;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::mpsc;
use tokio::sync::watch;
use tokio::time::sleep;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{Channel, Endpoint};
use tonic::{Request, metadata::MetadataValue};

const FETCH_PAGE_SIZE: u32 = 5_000;
const FETCH_MAX_BYTES: u32 = 2 * 1024 * 1024;
const SNAPSHOT_DELIVERY_BATCH: usize = 1_000;
const PRESENCE_GROUPS_PER_PACKET: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
pub enum HistoryFilter {
    #[default]
    ExcludeRetainedState,
    RetainedStateOnly,
    ExcludeState,
    All,
}

#[derive(Clone, PartialEq, Eq)]
pub struct TransportConfig {
    pub endpoint: String,
    pub group_ids: Vec<Vec<u8>>,
    pub device_signing_public_key: Vec<u8>,
    pub group_access_tokens: Vec<Vec<u8>>,
    pub device_auth: Vec<u8>,
}

impl TransportConfig {
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: normalize_endpoint(&endpoint.into()),
            group_ids: Vec::new(),
            device_signing_public_key: Vec::new(),
            group_access_tokens: Vec::new(),
            device_auth: Vec::new(),
        }
    }

    pub fn with_group_filter(
        mut self,
        group_ids: Vec<Vec<u8>>,
        device_signing_public_key: Vec<u8>,
    ) -> Self {
        self.group_ids = group_ids;
        self.device_signing_public_key = device_signing_public_key;
        self
    }

    pub fn with_access_proofs(
        mut self,
        group_access_tokens: Vec<Vec<u8>>,
        device_auth: Vec<u8>,
    ) -> Self {
        self.group_access_tokens = group_access_tokens;
        self.device_auth = device_auth;
        self
    }
}

pub struct HistorySync {
    pub cached_replay: Vec<Envelope>,
    pub replay: Vec<Envelope>,
    pub cache: ReplayCache,
    pub scanned: usize,
    pub total: u64,
    pub server_total: u64,
}

pub struct HistoryBatchSync {
    pub cached_delivered: u64,
    pub replay_delivered: u64,
    pub cache: ReplayCache,
    pub scanned: usize,
    pub total: u64,
    pub server_total: u64,
}

#[derive(Clone, Debug)]
pub struct ReplayCacheStore {
    path: PathBuf,
}

impl ReplayCacheStore {
    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load(&self) -> Option<ReplayCache> {
        let bytes = std::fs::read(&self.path)
            .or_else(|_| {
                let backup = self.path.with_extension("pb.bak");
                std::fs::read(backup)
            })
            .ok()?;
        let cache = ReplayCache::decode(bytes.as_slice()).ok()?;
        if cache.discovery_schema_version != REPLAY_CACHE_SCHEMA_VERSION {
            log::info!(
                "resetting server replay cache schema={} expected={}",
                cache.discovery_schema_version,
                REPLAY_CACHE_SCHEMA_VERSION
            );
            return None;
        }
        Some(cache)
    }

    pub fn save(&self, cache: &ReplayCache) {
        if let Some(parent) = self.path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            log::warn!("failed to create replay cache directory: {error}");
            return;
        }
        let temp = self.path.with_extension("tmp");
        let bytes = cache.encode_to_vec();
        let write_result = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&temp)?;
            std::io::Write::write_all(&mut file, &bytes)?;
            file.sync_all()?;
            let backup = self.path.with_extension("pb.bak");
            let had_existing = self.path.exists();
            if had_existing {
                let _ = std::fs::remove_file(&backup);
                std::fs::rename(&self.path, &backup)?;
            }
            if let Err(error) = std::fs::rename(&temp, &self.path) {
                if had_existing {
                    let _ = std::fs::rename(&backup, &self.path);
                }
                return Err(error);
            }
            Ok(())
        })();
        if let Err(error) = write_result {
            let _ = std::fs::remove_file(&temp);
            log::warn!("failed to install replay cache: {error}");
        }
    }
}

pub fn default_replay_cache_store() -> Option<ReplayCacheStore> {
    if let Some(directory) = std::env::var_os("FELRAX_PLUGIN_CACHE_DIR") {
        return Some(ReplayCacheStore::at(
            PathBuf::from(directory).join("map-replay.pb"),
        ));
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|path| {
                ReplayCacheStore::at(
                    path.join("Felrax")
                        .join("network-plugin")
                        .join("map-replay.pb"),
                )
            })
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|path| path.join(".local").join("share"))
            })
            .map(|path| {
                ReplayCacheStore::at(
                    path.join("felrax")
                        .join("network-plugin")
                        .join("map-replay.pb"),
                )
            })
    }
}

pub fn ordered_replay(envelopes: impl IntoIterator<Item = Envelope>) -> Vec<Envelope> {
    let mut seen = HashSet::new();
    envelopes
        .into_iter()
        .filter(|envelope| seen.insert(envelope.encode_to_vec()))
        .collect()
}

pub async fn sync_history<F>(
    addr: &str,
    cached: Option<ReplayCache>,
    on_progress: F,
) -> Result<HistorySync>
where
    F: FnMut(usize, u64) + Send,
{
    sync_history_with_config(&TransportConfig::new(addr), cached, on_progress).await
}

pub async fn sync_history_with_config<F>(
    config: &TransportConfig,
    cached: Option<ReplayCache>,
    mut on_progress: F,
) -> Result<HistorySync>
where
    F: FnMut(usize, u64) + Send,
{
    let channel = configured_endpoint(config.endpoint.clone())?
        .connect()
        .await
        .context("failed to connect for fetch")?;
    let mut client = FelraxBusClient::new(channel);

    if let Some(cache) = cached {
        let cached_replay = compact_discovery(cache.snapshot.clone());
        let mut discovery_snapshot = DiscoverySnapshot::from(cached_replay.clone());
        let mut history_discovery = DiscoverySnapshot::default();
        let first = fetch_page(&mut client, config, cache.cursor, 0, false, false).await?;
        if first.store_id == cache.store_id && first.high_watermark >= cache.cursor {
            let store_id = first.store_id.clone();
            let mut replay = Vec::new();
            let mut replay_seen = HashSet::new();
            let mut scanned = 0;
            let mut after = cache.cursor;
            let high_watermark = first.high_watermark;
            let server_total = first.message_count;
            let total = server_total;
            let mut page = first;
            loop {
                super::validate_fetch_page(&page, &store_id, high_watermark, after)?;
                scanned += page.items.len();
                on_progress(scanned, total);
                for envelope in history_replay(&page) {
                    if is_discovery(&envelope) {
                        discovery_snapshot.push(envelope.clone());
                        history_discovery.push(envelope);
                    } else if replay_seen.insert(envelope.encode_to_vec()) {
                        replay.push(envelope);
                    }
                }
                let next_after = page.items.last().map(|item| item.cursor).unwrap_or(after);
                if page.has_more && next_after == after {
                    return Err(anyhow::anyhow!(
                        "history fetch made no cursor progress at {}",
                        after
                    ));
                }
                after = next_after;
                if !page.has_more {
                    break;
                }
                page = fetch_page(
                    &mut client,
                    config,
                    after,
                    high_watermark.saturating_add(1),
                    false,
                    true,
                )
                .await?;
            }
            let snapshot = discovery_snapshot.into_vec();
            let mut ordered_replay = history_discovery.into_vec();
            ordered_replay.extend(replay);
            return Ok(HistorySync {
                cached_replay,
                replay: ordered_replay,
                cache: ReplayCache {
                    store_id: page.store_id,
                    cursor: high_watermark,
                    snapshot,
                    discovery_schema_version: REPLAY_CACHE_SCHEMA_VERSION,
                },
                scanned,
                total,
                server_total,
            });
        }
        log::info!("server store changed; rebuilding replay cache");
    }

    let first = fetch_page(&mut client, config, 0, 0, false, false).await?;
    let mut after = 0;
    let mut replay = Vec::new();
    let mut scanned = 0;
    let store_id = first.store_id.clone();
    let high_watermark = first.high_watermark;
    let server_total = first.message_count;
    let mut page = first;
    let mut discovery_snapshot = DiscoverySnapshot::default();
    let mut history_discovery = DiscoverySnapshot::default();
    let mut replay_seen = HashSet::new();
    loop {
        super::validate_fetch_page(&page, &store_id, high_watermark, after)?;
        scanned += page.items.len();
        on_progress(scanned, server_total);
        for envelope in history_replay(&page) {
            if is_discovery(&envelope) {
                discovery_snapshot.push(envelope.clone());
                history_discovery.push(envelope);
            } else if replay_seen.insert(envelope.encode_to_vec()) {
                replay.push(envelope);
            }
        }
        let next_after = page.items.last().map(|item| item.cursor).unwrap_or(after);
        if page.has_more && next_after == after {
            return Err(anyhow::anyhow!(
                "history fetch made no cursor progress at {}",
                after
            ));
        }
        after = next_after;
        if !page.has_more {
            break;
        }
        page = fetch_page(
            &mut client,
            config,
            after,
            high_watermark.saturating_add(1),
            false,
            true,
        )
        .await?;
    }

    let snapshot = discovery_snapshot.into_vec();
    let mut ordered_replay = history_discovery.into_vec();
    ordered_replay.extend(replay);
    Ok(HistorySync {
        cached_replay: Vec::new(),
        replay: ordered_replay,
        cache: ReplayCache {
            store_id,
            cursor: high_watermark,
            snapshot,
            discovery_schema_version: REPLAY_CACHE_SCHEMA_VERSION,
        },
        scanned,
        total: server_total,
        server_total,
    })
}

pub async fn sync_history_streaming_with_config<F, P>(
    config: &TransportConfig,
    cached: Option<ReplayCache>,
    on_progress: P,
    on_batch: F,
) -> Result<HistoryBatchSync>
where
    F: FnMut(Vec<Envelope>, bool) -> bool + Send,
    P: FnMut(usize, u64) + Send,
{
    sync_history_streaming_with_filter(
        config,
        cached,
        on_progress,
        on_batch,
        HistoryFilter::ExcludeRetainedState,
    )
    .await
}

pub async fn sync_retained_state_history_streaming_with_config<F, P>(
    config: &TransportConfig,
    cached: Option<ReplayCache>,
    on_progress: P,
    on_batch: F,
) -> Result<HistoryBatchSync>
where
    F: FnMut(Vec<Envelope>, bool) -> bool + Send,
    P: FnMut(usize, u64) + Send,
{
    sync_history_streaming_with_filter(
        config,
        cached,
        on_progress,
        on_batch,
        HistoryFilter::RetainedStateOnly,
    )
    .await
}

async fn sync_history_streaming_with_filter<F, P>(
    config: &TransportConfig,
    cached: Option<ReplayCache>,
    mut on_progress: P,
    mut on_batch: F,
    filter: HistoryFilter,
) -> Result<HistoryBatchSync>
where
    F: FnMut(Vec<Envelope>, bool) -> bool + Send,
    P: FnMut(usize, u64) + Send,
{
    let channel = configured_endpoint(config.endpoint.clone())?
        .connect()
        .await
        .context("failed to connect for fetch")?;
    let mut client = FelraxBusClient::new(channel);

    if let Some(cache) = cached {
        let cached_replay = compact_discovery(cache.snapshot.clone());
        let mut discovery_snapshot = DiscoverySnapshot::from(cached_replay.clone());
        let first =
            fetch_page_with_filter(&mut client, config, cache.cursor, 0, false, filter, false)
                .await?;
        if first.store_id == cache.store_id && first.high_watermark >= cache.cursor {
            let store_id = first.store_id.clone();
            let cached_delivered = cached_replay.len() as u64;
            if !cached_replay.is_empty() && !on_batch(cached_replay, true) {
                return Err(anyhow::anyhow!("history delivery rejected cached replay"));
            }
            let mut replay_seen = HashSet::new();
            let mut replay_delivered: u64 = 0;
            let mut scanned = 0;
            let mut after = cache.cursor;
            let high_watermark = first.high_watermark;
            let server_total = first.message_count;
            let total = server_total;
            let mut page = first;
            loop {
                super::validate_fetch_page(&page, &store_id, high_watermark, after)?;
                scanned += page.items.len();
                on_progress(scanned, total);
                let mut batch = Vec::new();
                for envelope in history_replay(&page) {
                    if is_discovery(&envelope) {
                        discovery_snapshot.push(envelope.clone());
                    }
                    if remember_replay(&mut replay_seen, &envelope) {
                        batch.push(envelope);
                    }
                }
                let delivered = batch.len() as u64;
                if delivered > 0 && !on_batch(batch, false) {
                    return Err(anyhow::anyhow!("history delivery rejected replay batch"));
                }
                replay_delivered = replay_delivered.saturating_add(delivered);
                let next_after = page.items.last().map(|item| item.cursor).unwrap_or(after);
                if page.has_more && next_after == after {
                    return Err(anyhow::anyhow!(
                        "history fetch made no cursor progress at {}",
                        after
                    ));
                }
                after = next_after;
                if !page.has_more {
                    return Ok(HistoryBatchSync {
                        cached_delivered,
                        replay_delivered,
                        cache: ReplayCache {
                            store_id: page.store_id,
                            cursor: high_watermark,
                            snapshot: discovery_snapshot.into_vec(),
                            discovery_schema_version: REPLAY_CACHE_SCHEMA_VERSION,
                        },
                        scanned,
                        total,
                        server_total,
                    });
                }
                page = fetch_page_with_filter(
                    &mut client,
                    config,
                    after,
                    high_watermark.saturating_add(1),
                    false,
                    filter,
                    true,
                )
                .await?;
            }
        }
        log::info!("server store changed; rebuilding replay cache");
    }

    let first = fetch_page_with_filter(&mut client, config, 0, 0, false, filter, false).await?;
    let mut after = 0;
    let mut scanned = 0;
    let store_id = first.store_id.clone();
    let high_watermark = first.high_watermark;
    let server_total = first.message_count;
    let mut page = first;
    let mut discovery_snapshot = DiscoverySnapshot::default();
    let mut replay_seen = HashSet::new();
    let mut replay_delivered: u64 = 0;
    loop {
        super::validate_fetch_page(&page, &store_id, high_watermark, after)?;
        scanned += page.items.len();
        on_progress(scanned, server_total);
        let mut batch = Vec::new();
        for envelope in history_replay(&page) {
            if is_discovery(&envelope) {
                discovery_snapshot.push(envelope.clone());
            }
            if remember_replay(&mut replay_seen, &envelope) {
                batch.push(envelope);
            }
        }
        let delivered = batch.len() as u64;
        if delivered > 0 && !on_batch(batch, false) {
            return Err(anyhow::anyhow!("history delivery rejected replay batch"));
        }
        replay_delivered = replay_delivered.saturating_add(delivered);
        let next_after = page.items.last().map(|item| item.cursor).unwrap_or(after);
        if page.has_more && next_after == after {
            return Err(anyhow::anyhow!(
                "history fetch made no cursor progress at {}",
                after
            ));
        }
        after = next_after;
        if !page.has_more {
            return Ok(HistoryBatchSync {
                cached_delivered: 0,
                replay_delivered,
                cache: ReplayCache {
                    store_id,
                    cursor: high_watermark,
                    snapshot: discovery_snapshot.into_vec(),
                    discovery_schema_version: REPLAY_CACHE_SCHEMA_VERSION,
                },
                scanned,
                total: server_total,
                server_total,
            });
        }
        page = fetch_page_with_filter(
            &mut client,
            config,
            after,
            high_watermark.saturating_add(1),
            false,
            filter,
            true,
        )
        .await?;
    }
}

pub async fn sync_map_state_streaming_with_config<F, P>(
    config: &TransportConfig,
    cached: Option<ReplayCache>,
    mut on_progress: P,
    mut on_batch: F,
) -> Result<HistoryBatchSync>
where
    F: FnMut(Vec<Envelope>, bool, bool) -> bool + Send,
    P: FnMut(usize, u64) + Send,
{
    let started = Instant::now();
    let channel = configured_endpoint(config.endpoint.clone())?
        .connect()
        .await
        .context("failed to connect for map snapshot")?;
    let mut client = FelraxBusClient::new(channel);
    let first = fetch_snapshot_page(&mut client, config, 0, false).await?;
    if !first.current_state_only {
        log::warn!(
            "Server has no current-state snapshot; using cursor-ordered history replay store={}",
            first.store_id
        );
        return sync_history_streaming_with_config(config, cached, on_progress, |batch, cache| {
            on_batch(batch, cache, false)
        })
        .await;
    }
    let store_id = first.store_id.clone();
    let snapshot_watermark = first.high_watermark;
    let cache_cursor = cached
        .as_ref()
        .filter(|cache| cache.store_id == store_id && cache.cursor <= snapshot_watermark)
        .map(|cache| cache.cursor);
    let cached_replay = cache_cursor
        .and(cached.as_ref())
        .map(|cache| compact_discovery(cache.snapshot.clone()))
        .unwrap_or_default();
    let cached_delivered = cached_replay.len() as u64;
    if !cached_replay.is_empty() && !on_batch(cached_replay.clone(), true, false) {
        anyhow::bail!("history delivery rejected cached replay");
    }
    let mut replay_seen = HashSet::new();
    for envelope in &cached_replay {
        remember_replay(&mut replay_seen, envelope);
    }
    let mut discovery = DiscoverySnapshot::from(cached_replay);
    let mut scanned = 0usize;
    let mut replay_delivered = 0u64;

    let mut state_delivered = 0usize;
    let mut snapshot_before = snapshot_watermark.saturating_add(1);
    let mut page = first;
    loop {
        super::validate_snapshot_page(&page, &store_id, snapshot_watermark, snapshot_before)?;
        anyhow::ensure!(page.current_state_only, "map snapshot changed during fetch");
        scanned += page.items.len();
        on_progress(scanned, scanned as u64);
        let mut state = history_replay(&page).collect::<Vec<_>>();
        state.reverse();
        state.retain(|envelope| remember_replay(&mut replay_seen, envelope));
        for envelope in state.iter().filter(|envelope| is_discovery(envelope)) {
            discovery.push(envelope.clone());
        }
        state_delivered += state.len();
        for batch in state.chunks(SNAPSHOT_DELIVERY_BATCH) {
            replay_delivered += batch.len() as u64;
            anyhow::ensure!(
                on_batch(batch.to_vec(), false, true),
                "map snapshot delivery rejected"
            );
        }
        let next_before = page
            .items
            .last()
            .map(|item| item.cursor)
            .unwrap_or(snapshot_before);
        if !page.has_more {
            break;
        }
        anyhow::ensure!(
            next_before < snapshot_before,
            "map snapshot made no cursor progress"
        );
        snapshot_before = next_before;
        page = fetch_snapshot_page(&mut client, config, snapshot_before, true).await?;
    }
    let state_scanned = scanned;
    let snapshot_fetch_ms = started.elapsed().as_millis();
    log::info!(
        "Current map state delivered state_items={} delivered={} cursor={} cached_cursor={:?} fetch_ms={} total_ms={}",
        state_scanned,
        state_delivered,
        snapshot_watermark,
        cache_cursor,
        snapshot_fetch_ms,
        started.elapsed().as_millis()
    );

    let history_started = Instant::now();
    let mut history_items = 0usize;
    let mut after = cache_cursor.unwrap_or(0);
    let mut total = state_scanned as u64;
    if after < snapshot_watermark {
        let mut history = fetch_page_with_filter(
            &mut client,
            config,
            after,
            snapshot_watermark.saturating_add(1),
            false,
            HistoryFilter::ExcludeState,
            false,
        )
        .await?;
        let history_total = history.message_count;
        loop {
            super::validate_fetch_page(&history, &store_id, snapshot_watermark, after)?;
            scanned += history.items.len();
            history_items += history.items.len();
            total = (state_scanned as u64)
                .saturating_add(history_total)
                .max(scanned as u64);
            on_progress(scanned, total);
            let mut batch = Vec::new();
            for envelope in history_replay(&history) {
                if is_discovery(&envelope) {
                    discovery.push(envelope.clone());
                }
                if remember_replay(&mut replay_seen, &envelope) {
                    batch.push(envelope);
                }
            }
            replay_delivered += batch.len() as u64;
            if !batch.is_empty() && !on_batch(batch, false, false) {
                anyhow::bail!("map history catch-up delivery rejected");
            }
            let next_after = history
                .items
                .last()
                .map(|item| item.cursor)
                .unwrap_or(after);
            if !history.has_more {
                break;
            }
            anyhow::ensure!(
                next_after > after,
                "map history catch-up made no cursor progress"
            );
            after = next_after;
            history = fetch_page_with_filter(
                &mut client,
                config,
                after,
                snapshot_watermark.saturating_add(1),
                false,
                HistoryFilter::ExcludeState,
                true,
            )
            .await?;
        }
    }
    let history_ms = history_started.elapsed().as_millis();

    let mut after = snapshot_watermark;
    let mut delta = fetch_page_with_filter(
        &mut client,
        config,
        after,
        0,
        false,
        HistoryFilter::All,
        false,
    )
    .await?;
    let delta_watermark = delta.high_watermark;
    let server_total = delta.message_count;
    let mut delta_items = 0usize;
    loop {
        super::validate_fetch_page(&delta, &store_id, delta_watermark, after)?;
        scanned += delta.items.len();
        delta_items += delta.items.len();
        total = total.max(scanned as u64);
        on_progress(scanned, total);
        let mut batch = Vec::new();
        for envelope in history_replay(&delta) {
            if is_discovery(&envelope) {
                discovery.push(envelope.clone());
            }
            if remember_replay(&mut replay_seen, &envelope) {
                batch.push(envelope);
            }
        }
        replay_delivered += batch.len() as u64;
        if !batch.is_empty() && !on_batch(batch, false, false) {
            anyhow::bail!("map catch-up delivery rejected");
        }
        let next_after = delta.items.last().map(|item| item.cursor).unwrap_or(after);
        if !delta.has_more {
            break;
        }
        anyhow::ensure!(next_after > after, "map catch-up made no cursor progress");
        after = next_after;
        delta = fetch_page_with_filter(
            &mut client,
            config,
            after,
            delta_watermark.saturating_add(1),
            false,
            HistoryFilter::All,
            true,
        )
        .await?;
    }
    log::info!(
        "History sync complete state_items={} history_items={} history_ms={} delta_items={} delivered={} total_ms={} cursor={}",
        state_scanned,
        history_items,
        history_ms,
        delta_items,
        replay_delivered,
        started.elapsed().as_millis(),
        delta_watermark
    );
    Ok(HistoryBatchSync {
        cached_delivered,
        replay_delivered,
        cache: ReplayCache {
            store_id,
            cursor: delta_watermark,
            snapshot: discovery.into_vec(),
            discovery_schema_version: REPLAY_CACHE_SCHEMA_VERSION,
        },
        scanned,
        total,
        server_total,
    })
}

fn history_replay(page: &FetchPage) -> impl Iterator<Item = Envelope> + '_ {
    page.items.iter().filter_map(|item| {
        item.envelope
            .clone()
            .filter(|envelope| match envelope.body.as_ref() {
                Some(envelope::Body::StaticGroup(_) | envelope::Body::Transport(_)) => true,
                Some(envelope::Body::Discovery(_)) => {
                    !discovery_snapshot_keys(envelope, unix_seconds()).is_empty()
                }
                _ => false,
            })
    })
}

fn remember_replay(seen: &mut HashSet<Vec<u8>>, envelope: &Envelope) -> bool {
    if envelope.transport_uid.is_empty() {
        return true;
    }
    seen.insert(envelope.transport_uid.clone())
}

fn is_discovery(envelope: &Envelope) -> bool {
    matches!(envelope.body.as_ref(), Some(envelope::Body::Discovery(_)))
}

fn compact_discovery(envelopes: impl IntoIterator<Item = Envelope>) -> Vec<Envelope> {
    let mut snapshot = DiscoverySnapshot::default();
    for envelope in envelopes {
        snapshot.push(envelope);
    }
    snapshot.into_vec()
}

#[derive(Default)]
struct DiscoverySnapshot {
    positions: HashMap<String, usize>,
    entries: Vec<DiscoverySnapshotEntry>,
}

struct DiscoverySnapshotEntry {
    envelope: Envelope,
    active_keys: usize,
}

impl FromIterator<Envelope> for DiscoverySnapshot {
    fn from_iter<T: IntoIterator<Item = Envelope>>(iter: T) -> Self {
        let mut snapshot = Self::default();
        for envelope in iter {
            snapshot.push(envelope);
        }
        snapshot
    }
}

impl DiscoverySnapshot {
    fn from(envelopes: impl IntoIterator<Item = Envelope>) -> Self {
        envelopes.into_iter().collect()
    }

    fn push(&mut self, envelope: Envelope) {
        let keys = discovery_snapshot_keys(&envelope, unix_seconds());
        if keys.is_empty() {
            return;
        }
        let index = self.entries.len();
        let mut active_keys = 0;
        for key in keys {
            if let Some(previous) = self.positions.insert(key, index) {
                self.entries[previous].active_keys =
                    self.entries[previous].active_keys.saturating_sub(1);
            }
            active_keys += 1;
        }
        self.entries.push(DiscoverySnapshotEntry {
            envelope,
            active_keys,
        });
    }

    fn into_vec(self) -> Vec<Envelope> {
        self.entries
            .into_iter()
            .filter_map(|entry| (entry.active_keys != 0).then_some(entry.envelope))
            .collect()
    }
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn discovery_snapshot_keys(envelope: &Envelope, now: u64) -> Vec<String> {
    let Some(envelope::Body::Discovery(payload)) = envelope.body.as_ref() else {
        return Vec::new();
    };
    let Ok(packet) = DiscoveryPacket::decode(payload.packet.as_slice()) else {
        return Vec::new();
    };
    match packet.body {
        Some(discovery_packet::Body::Announcement(value)) if value.expires_at >= now => {
            vec![format!(
                "announcement:{}",
                binary_id(&value.signing_public_key)
            )]
        }
        Some(discovery_packet::Body::Presence(value))
            if value.expires_at >= now
                && !value.group_ids.is_empty()
                && value.group_ids.len() <= PRESENCE_GROUPS_PER_PACKET
                && value.group_ids.iter().all(|group_id| {
                    group_id.len() == 16 && group_id.iter().any(|byte| *byte != 0)
                })
                && value.group_ids.windows(2).all(|pair| pair[0] < pair[1]) =>
        {
            value
                .group_ids
                .iter()
                .map(|group_id| {
                    format!(
                        "presence:{}:{}",
                        binary_id(group_id),
                        binary_id(&value.member_id)
                    )
                })
                .collect()
        }
        Some(discovery_packet::Body::Invite(value))
            if value.invite_id.len() == 16 && value.expires_at >= now =>
        {
            vec![format!("invite:{}", binary_id(&value.invite_id))]
        }
        Some(discovery_packet::Body::InviteDecision(value)) if value.expires_at >= now => {
            vec![format!(
                "invite-decision:{}:{}",
                binary_id(&value.invite_id),
                binary_id(&value.signing_public_key)
            )]
        }
        Some(discovery_packet::Body::GroupEvent(value)) if value.expires_at >= now => {
            vec![format!(
                "group-event:{}:{}:{}",
                binary_id(&value.group_id),
                value.event_type,
                binary_id(&value.sender_signing_public_key)
            )]
        }
        Some(discovery_packet::Body::Sealed(value))
            if value.expires_at >= now && value.packet_id.len() == 16 =>
        {
            vec![format!(
                "sealed:{}{}:{}",
                binary_id(&value.target_signing_public_key),
                binary_id(&value.group_id),
                binary_id(&value.packet_id)
            )]
        }
        _ => Vec::new(),
    }
}

fn binary_id(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(result, "{byte:02x}");
    }
    result
}

async fn fetch_page(
    client: &mut FelraxBusClient<Channel>,
    config: &TransportConfig,
    after_cursor: u64,
    before_cursor: u64,
    newest_first: bool,
    skip_message_count: bool,
) -> Result<FetchPage> {
    fetch_page_with_filter(
        client,
        config,
        after_cursor,
        before_cursor,
        newest_first,
        HistoryFilter::ExcludeRetainedState,
        skip_message_count,
    )
    .await
}

async fn fetch_page_with_filter(
    client: &mut FelraxBusClient<Channel>,
    config: &TransportConfig,
    after_cursor: u64,
    before_cursor: u64,
    newest_first: bool,
    filter: HistoryFilter,
    skip_message_count: bool,
) -> Result<FetchPage> {
    send_fetch(
        client,
        config,
        FetchRequest {
            after_cursor,
            before_cursor,
            limit: FETCH_PAGE_SIZE,
            newest_first,
            max_bytes: FETCH_MAX_BYTES,
            exclude_retained_state_history: matches!(
                filter,
                HistoryFilter::ExcludeRetainedState | HistoryFilter::ExcludeState
            ),
            retained_state_only: matches!(filter, HistoryFilter::RetainedStateOnly),
            exclude_state: matches!(filter, HistoryFilter::ExcludeState),
            skip_message_count,
            ..FetchRequest::default()
        },
    )
    .await
}

async fn fetch_snapshot_page(
    client: &mut FelraxBusClient<Channel>,
    config: &TransportConfig,
    before_cursor: u64,
    skip_message_count: bool,
) -> Result<FetchPage> {
    send_fetch(
        client,
        config,
        FetchRequest {
            before_cursor,
            limit: FETCH_PAGE_SIZE,
            newest_first: true,
            max_bytes: FETCH_MAX_BYTES,
            current_state_only: true,
            sender_scoped_state: true,
            skip_message_count,
            ..FetchRequest::default()
        },
    )
    .await
}

async fn send_fetch(
    client: &mut FelraxBusClient<Channel>,
    config: &TransportConfig,
    request: FetchRequest,
) -> Result<FetchPage> {
    let started = Instant::now();
    let after_cursor = request.after_cursor;
    let mut request = group_filtered_request(request, config)?;
    request.set_timeout(Duration::from_secs(30));
    let page = tokio::time::timeout(Duration::from_secs(30), client.fetch(request))
        .await
        .context("history page fetch timed out")??
        .into_inner();
    log::debug!(
        "History page fetched after={} items={} has_more={} fetch_ms={}",
        after_cursor,
        page.items.len(),
        page.has_more,
        started.elapsed().as_millis(),
    );
    Ok(page)
}

pub async fn fetch_history_page(addr: &str, request: FetchRequest) -> Result<FetchPage> {
    let config = TransportConfig::new(addr);
    let channel = configured_endpoint(config.endpoint.clone())?
        .connect()
        .await
        .context("failed to connect for fetch")?;
    let mut client = FelraxBusClient::new(channel);
    Ok(client
        .fetch(group_filtered_request(request, &config)?)
        .await?
        .into_inner())
}

pub struct TransportClient {
    tx: mpsc::Sender<Envelope>,
    shutdown: watch::Sender<bool>,
}

impl TransportClient {
    pub const fn capabilities() -> TransportCapabilities {
        TransportCapabilities::history_stream()
    }

    pub async fn start<F, G, H>(
        addr: &str,
        on_event: F,
        on_connected: G,
        on_disconnected: H,
    ) -> Result<Arc<Self>>
    where
        F: Fn(Envelope) + Send + Sync + 'static,
        G: Fn(u64) + Send + Sync + 'static,
        H: Fn(u64) + Send + Sync + 'static,
    {
        Self::start_with_config(
            TransportConfig::new(addr),
            on_event,
            on_connected,
            on_disconnected,
        )
        .await
    }

    pub async fn start_with_config<F, G, H>(
        config: TransportConfig,
        on_event: F,
        on_connected: G,
        on_disconnected: H,
    ) -> Result<Arc<Self>>
    where
        F: Fn(Envelope) + Send + Sync + 'static,
        G: Fn(u64) + Send + Sync + 'static,
        H: Fn(u64) + Send + Sync + 'static,
    {
        let (tx, mut rx) = mpsc::channel::<Envelope>(4_096);
        let (shutdown, mut shutdown_rx) = watch::channel(false);
        let on_event = Arc::new(on_event);
        let on_connected = Arc::new(on_connected);
        let on_disconnected = Arc::new(on_disconnected);
        let config = config.clone();
        tokio::spawn({
            let on_event = on_event.clone();
            let on_connected = on_connected.clone();
            let on_disconnected = on_disconnected.clone();
            async move {
                let mut pending = None;
                let mut reconnect_delay = Duration::from_millis(250);
                let mut generation = 0_u64;
                loop {
                    if *shutdown_rx.borrow() {
                        return;
                    }
                    let channel = match connect_with_retry(&config, Duration::from_secs(10)).await {
                        Ok(channel) => channel,
                        Err(error) => {
                            log::error!(
                                "grpc connection failed: {error:#}; retrying in {reconnect_delay:?}"
                            );
                            sleep(reconnect_delay).await;
                            reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                            continue;
                        }
                    };
                    let mut client = FelraxBusClient::new(channel);
                    let (stream_tx, stream_rx) = mpsc::channel::<Envelope>(128);
                    let request =
                        match group_filtered_request(ReceiverStream::new(stream_rx), &config) {
                            Ok(request) => request,
                            Err(error) => {
                                log::error!("grpc authorization setup failed: {error:#}");
                                return;
                            }
                        };
                    let mut response = match client.stream(request).await {
                        Ok(response) => response.into_inner(),
                        Err(error) => {
                            log::error!("grpc stream setup failed: {error:#}");
                            sleep(reconnect_delay).await;
                            reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                            continue;
                        }
                    };
                    log::info!("grpc stream established");
                    generation = generation.saturating_add(1);
                    on_connected(generation);
                    let connected_at = Instant::now();
                    if let Some(envelope) = pending.take()
                        && let Err(error) = stream_tx.send(envelope).await
                    {
                        pending = Some(error.0);
                        on_disconnected(generation);
                        reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                        sleep(reconnect_delay).await;
                        continue;
                    }
                    loop {
                        tokio::select! {
                            changed = shutdown_rx.changed() => {
                                if changed.is_ok() && *shutdown_rx.borrow() {
                                    return;
                                }
                            }
                            outbound = rx.recv() => {
                                let Some(envelope) = outbound else { return; };
                                if let Err(error) = stream_tx.send(envelope).await {
                                    pending = Some(error.0);
                                    break;
                                }
                            }
                            inbound = response.message() => match inbound {
                                Ok(Some(envelope)) => on_event(envelope),
                                Ok(None) => {
                                    log::warn!("grpc stream ended by server; reconnecting");
                                    on_disconnected(generation);
                                    break;
                                }
                                Err(error) => {
                                    log::warn!("grpc stream receive failed: {error:#}; reconnecting");
                                    on_disconnected(generation);
                                    break;
                                }
                            }
                        }
                    }
                    if connected_at.elapsed() >= Duration::from_secs(5) {
                        reconnect_delay = Duration::from_millis(250);
                    } else {
                        reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                    }
                    sleep(reconnect_delay).await;
                }
            }
        });
        Ok(Arc::new(Self { tx, shutdown }))
    }

    pub async fn send(&self, envelope: Envelope) {
        let _ = self.tx.send(envelope).await;
    }

    #[allow(clippy::result_large_err)]
    pub fn try_send(&self, envelope: Envelope) -> Result<(), Envelope> {
        self.tx
            .try_send(envelope)
            .map_err(|error| error.into_inner())
    }

    pub fn stop(&self) {
        let _ = self.shutdown.send(true);
    }
}

async fn connect_with_retry(config: &TransportConfig, timeout: Duration) -> Result<Channel> {
    let started = Instant::now();
    let mut last_error = None;
    while started.elapsed() < timeout {
        match configured_endpoint(config.endpoint.clone())?
            .connect()
            .await
        {
            Ok(channel) => return Ok(channel),
            Err(error) => {
                last_error = Some(error);
                sleep(Duration::from_millis(500)).await;
            }
        }
    }
    Err(last_error
        .map(|error| anyhow::anyhow!("grpc connection timeout: {error:#}"))
        .unwrap_or_else(|| anyhow::anyhow!("grpc connection timeout")))
}

fn configured_endpoint(url: String) -> Result<Endpoint> {
    Ok(Endpoint::new(url)
        .context("invalid grpc url")?
        .tcp_keepalive(Some(Duration::from_secs(30)))
        .http2_keep_alive_interval(Duration::from_secs(30))
        .keep_alive_timeout(Duration::from_secs(10))
        .keep_alive_while_idle(true))
}

fn normalize_endpoint(endpoint: &str) -> String {
    let endpoint = endpoint.trim().trim_end_matches('/');
    if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
        endpoint.to_owned()
    } else {
        format!("http://{endpoint}")
    }
}

fn group_filtered_request<T>(value: T, config: &TransportConfig) -> Result<Request<T>> {
    let mut request = Request::new(value);
    let group_ids = config
        .group_ids
        .iter()
        .enumerate()
        .map(|(index, group_id)| {
            match config
                .group_access_tokens
                .get(index)
                .filter(|token| !token.is_empty())
            {
                Some(token) => format!("{}:{}", binary_id(group_id), binary_id(token)),
                None => binary_id(group_id),
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    let group_value =
        MetadataValue::try_from(group_ids.as_str()).context("invalid group filter metadata")?;
    request
        .metadata_mut()
        .insert("x-felrax-groups", group_value);
    if !config.device_signing_public_key.is_empty() {
        let device_key = binary_id(&config.device_signing_public_key);
        let device_value = MetadataValue::try_from(device_key.as_str())
            .context("invalid device signing key metadata")?;
        request
            .metadata_mut()
            .insert("x-felrax-device-key", device_value);
        if !config.device_auth.is_empty() {
            let auth_value = MetadataValue::try_from(binary_id(&config.device_auth).as_str())
                .context("invalid device auth metadata")?;
            request
                .metadata_mut()
                .insert("x-felrax-device-auth", auth_value);
        }
    }
    Ok(request)
}

#[cfg(test)]
mod tests {
    use prost::Message as _;
    #[test]
    fn https_endpoint_has_an_explicit_tls_provider() {
        assert!(super::configured_endpoint("https://example.org:443".into()).is_ok());
    }

    use super::{
        DiscoveryPacket, Envelope, REPLAY_CACHE_SCHEMA_VERSION, ReplayCache, ReplayCacheStore,
        SystemTime, UNIX_EPOCH, compact_discovery, discovery_packet, envelope, unix_seconds,
    };
    use crate::proto::{
        discovery::{DeviceAnnouncement, GroupPresence},
        message::{DiscoveryPayload, Version},
    };

    #[test]
    fn discovery_snapshot_keeps_latest_live_announcement_per_device() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let announcement = |transport_uid: u8, name: &str, expires_at: u64| {
            let packet = DiscoveryPacket {
                version: 1,
                body: Some(discovery_packet::Body::Announcement(DeviceAnnouncement {
                    discovery_id: vec![transport_uid; 16],
                    display_name: name.to_owned(),
                    signing_public_key: vec![1; 32],
                    encryption_public_key: vec![2; 32],
                    capability_flags: 1,
                    expires_at,
                    signature: vec![3; 64],
                })),
            };
            Envelope {
                version: Version::Version1 as i32,
                transport_uid: vec![transport_uid; 16],
                group_id: vec![0; 16],
                body: Some(envelope::Body::Discovery(DiscoveryPayload {
                    packet: packet.encode_to_vec(),
                })),
            }
        };

        let snapshot = compact_discovery([
            announcement(1, "old", now + 300),
            announcement(2, "latest", now + 600),
            announcement(3, "expired", now.saturating_sub(1)),
        ]);

        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].transport_uid, vec![2; 16]);
    }

    #[test]
    fn discovery_snapshot_compacts_overlapping_presence_batches_per_group() {
        let now = unix_seconds();
        let presence = |transport_uid: u8, group_ids: &[u8]| {
            let packet = DiscoveryPacket {
                version: 1,
                body: Some(discovery_packet::Body::Presence(GroupPresence {
                    group_ids: group_ids
                        .iter()
                        .map(|group_id| vec![*group_id; 16])
                        .collect(),
                    member_id: vec![9; 8],
                    observed_at: now,
                    expires_at: now + 600,
                    display_name: String::new(),
                    signature: vec![3; 64],
                })),
            };
            Envelope {
                version: Version::Version1 as i32,
                transport_uid: vec![transport_uid; 8],
                group_id: Vec::new(),
                body: Some(envelope::Body::Discovery(DiscoveryPayload {
                    packet: packet.encode_to_vec(),
                })),
            }
        };

        let compact = compact_discovery([
            presence(1, &[1, 2]),
            presence(2, &[2, 3]),
            presence(3, &[1]),
        ]);
        assert_eq!(compact.len(), 2);
        assert_eq!(compact[0].transport_uid, vec![2; 8]);
        assert_eq!(compact[1].transport_uid, vec![3; 8]);

        let compact = compact_discovery([
            presence(1, &[1, 2]),
            presence(2, &[2, 3]),
            presence(4, &[1, 2, 3]),
        ]);
        assert_eq!(compact.len(), 1);
        assert_eq!(compact[0].transport_uid, vec![4; 8]);
    }

    #[test]
    fn discovery_snapshot_drops_packets_from_an_incompatible_schema() {
        let envelope = Envelope {
            version: Version::Version1 as i32,
            transport_uid: vec![1; 8],
            group_id: Vec::new(),
            body: Some(envelope::Body::Discovery(DiscoveryPayload {
                packet: vec![8, 1, 82, 1, 63],
            })),
        };

        assert!(compact_discovery([envelope]).is_empty());
    }

    #[test]
    fn replay_cache_store_rejects_incompatible_discovery_schema() {
        let path = std::env::temp_dir().join(format!(
            "felrax-replay-cache-{}-{}.pb",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = ReplayCacheStore::at(path.clone());
        std::fs::write(
            &path,
            ReplayCache {
                store_id: "store".to_owned(),
                cursor: 1,
                snapshot: Vec::new(),
                discovery_schema_version: 0,
            }
            .encode_to_vec(),
        )
        .unwrap();

        assert!(store.load().is_none());
        store.save(&ReplayCache {
            store_id: "store".to_owned(),
            cursor: 1,
            snapshot: Vec::new(),
            discovery_schema_version: REPLAY_CACHE_SCHEMA_VERSION,
        });
        let cache = store.load().unwrap();
        assert_eq!(cache.store_id, "store");
        assert_eq!(cache.cursor, 1);
        assert!(cache.snapshot.is_empty());
        assert_eq!(cache.discovery_schema_version, REPLAY_CACHE_SCHEMA_VERSION);
        std::fs::remove_file(path.with_extension("pb.bak")).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
