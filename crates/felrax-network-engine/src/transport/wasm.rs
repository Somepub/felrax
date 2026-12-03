//! WebAssembly network transport and history synchronization.

use crate::proto::discovery::{DiscoveryPacket, discovery_packet};
use crate::proto::message::{
    Envelope, FetchPage, FetchRequest, ReplayCache, StoredEnvelope, envelope,
};
use crate::transport::{REPLAY_CACHE_SCHEMA_VERSION, TransportCapabilities};
use anyhow::{Result, anyhow};
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use prost::Message as _;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;
use wasm_bindgen::{JsCast, JsValue};

const FETCH_PAGE_SIZE: u32 = 5_000;
const FETCH_MAX_BYTES: u32 = 2 * 1024 * 1024;
const SNAPSHOT_DELIVERY_BATCH: usize = 1_000;
const PRESENCE_GROUPS_PER_PACKET: usize = 16;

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

#[derive(Clone, Debug, Default)]
pub struct ReplayCacheStore;

impl ReplayCacheStore {
    pub fn load(&self) -> Option<ReplayCache> {
        None
    }

    pub fn save(&self, _cache: &ReplayCache) {}
}

pub fn default_replay_cache_store() -> Option<ReplayCacheStore> {
    None
}

pub fn ordered_replay(envelopes: impl IntoIterator<Item = Envelope>) -> Vec<Envelope> {
    let mut seen = HashSet::new();
    envelopes
        .into_iter()
        .filter(|envelope| seen.insert(envelope.encode_to_vec()))
        .collect()
}

pub struct TransportClient {
    fetch_fn: Function,
    send_fn: Function,
}

impl TransportClient {
    pub const fn capabilities() -> TransportCapabilities {
        TransportCapabilities::history_stream()
    }

    pub fn start(transport: &JsValue) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            fetch_fn: get_function(transport, "fetch")?,
            send_fn: get_function(transport, "send")?,
        }))
    }

    pub async fn send(&self, envelope: Envelope) {
        if let Err(error) = call_send(&self.send_fn, envelope.encode_to_vec()).await {
            log::warn!("outbound send failed: {error:#}");
        }
    }

    pub fn try_send(&self, envelope: Envelope) -> Result<(), Envelope> {
        let send_fn = self.send_fn.clone();
        let bytes = envelope.encode_to_vec();
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(error) = call_send(&send_fn, bytes).await {
                log::warn!("outbound send failed: {error:#}");
            }
        });
        Ok(())
    }

    async fn fetch_page(
        &self,
        after_cursor: u64,
        before_cursor: u64,
        newest_first: bool,
        skip_message_count: bool,
    ) -> Result<FetchPage> {
        call_fetch(
            &self.fetch_fn,
            after_cursor,
            before_cursor,
            FETCH_PAGE_SIZE,
            FETCH_MAX_BYTES,
            newest_first,
            false,
            true,
            false,
            false,
            skip_message_count,
        )
        .await
    }

    async fn fetch_plain_page(
        &self,
        after_cursor: u64,
        before_cursor: u64,
        skip_message_count: bool,
    ) -> Result<FetchPage> {
        call_fetch(
            &self.fetch_fn,
            after_cursor,
            before_cursor,
            FETCH_PAGE_SIZE,
            FETCH_MAX_BYTES,
            false,
            false,
            true,
            false,
            true,
            skip_message_count,
        )
        .await
    }

    async fn fetch_all_page(
        &self,
        after_cursor: u64,
        before_cursor: u64,
        skip_message_count: bool,
    ) -> Result<FetchPage> {
        call_fetch(
            &self.fetch_fn,
            after_cursor,
            before_cursor,
            FETCH_PAGE_SIZE,
            FETCH_MAX_BYTES,
            false,
            false,
            false,
            false,
            false,
            skip_message_count,
        )
        .await
    }

    async fn fetch_state_page(&self, before_cursor: u64) -> Result<FetchPage> {
        call_fetch(
            &self.fetch_fn,
            0,
            before_cursor,
            FETCH_PAGE_SIZE,
            FETCH_MAX_BYTES,
            true,
            true,
            false,
            false,
            false,
            false,
        )
        .await
    }

    pub fn stop(&self) {}
}

pub async fn sync_history<F>(
    transport: &TransportClient,
    cached: Option<ReplayCache>,
    mut on_progress: F,
) -> Result<HistorySync>
where
    F: FnMut(usize, u64),
{
    if let Some(cache) = cached {
        let cached_replay = compact_discovery(cache.snapshot.clone());
        let mut discovery_snapshot = DiscoverySnapshot::from(cached_replay.clone());
        let mut history_discovery = DiscoverySnapshot::default();
        let first = transport.fetch_page(cache.cursor, 0, false, false).await?;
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
                    return Err(anyhow!(
                        "history fetch made no cursor progress at {}",
                        after
                    ));
                }
                after = next_after;
                if !page.has_more {
                    break;
                }
                page = transport
                    .fetch_page(after, high_watermark.saturating_add(1), false, true)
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

    let first = transport.fetch_page(0, 0, false, false).await?;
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
            return Err(anyhow!(
                "history fetch made no cursor progress at {}",
                after
            ));
        }
        after = next_after;
        if !page.has_more {
            break;
        }
        page = transport
            .fetch_page(after, high_watermark.saturating_add(1), false, true)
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

pub async fn sync_history_streaming<F, P>(
    transport: &TransportClient,
    cached: Option<ReplayCache>,
    mut on_progress: P,
    mut on_batch: F,
) -> Result<HistoryBatchSync>
where
    F: FnMut(Vec<Envelope>, bool) -> bool,
    P: FnMut(usize, u64),
{
    if let Some(cache) = cached {
        let cached_replay = compact_discovery(cache.snapshot.clone());
        let mut discovery_snapshot = DiscoverySnapshot::from(cached_replay.clone());
        let first = transport.fetch_page(cache.cursor, 0, false, false).await?;
        if first.store_id == cache.store_id && first.high_watermark >= cache.cursor {
            let store_id = first.store_id.clone();
            let cached_delivered = cached_replay.len() as u64;
            if !cached_replay.is_empty() && !on_batch(cached_replay, true) {
                return Err(anyhow!("history delivery rejected cached replay"));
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
                    return Err(anyhow!("history delivery rejected replay batch"));
                }
                replay_delivered = replay_delivered.saturating_add(delivered);
                let next_after = page.items.last().map(|item| item.cursor).unwrap_or(after);
                if page.has_more && next_after == after {
                    return Err(anyhow!(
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
                page = transport
                    .fetch_page(after, high_watermark.saturating_add(1), false, true)
                    .await?;
            }
        }
        log::info!("server store changed; rebuilding replay cache");
    }

    let first = transport.fetch_page(0, 0, false, false).await?;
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
            return Err(anyhow!("history delivery rejected replay batch"));
        }
        replay_delivered = replay_delivered.saturating_add(delivered);
        let next_after = page.items.last().map(|item| item.cursor).unwrap_or(after);
        if page.has_more && next_after == after {
            return Err(anyhow!(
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
        page = transport
            .fetch_page(after, high_watermark.saturating_add(1), false, true)
            .await?;
    }
}

pub async fn sync_map_state_streaming<F, P>(
    transport: &TransportClient,
    cached: Option<ReplayCache>,
    mut on_progress: P,
    mut on_batch: F,
) -> Result<HistoryBatchSync>
where
    F: FnMut(Vec<Envelope>, bool, bool) -> bool,
    P: FnMut(usize, u64),
{
    let first = transport.fetch_state_page(0).await?;
    if !first.current_state_only {
        log::warn!(
            "Server has no current-state snapshot; using cursor-ordered history replay store={}",
            first.store_id
        );
        return sync_history_streaming(transport, cached, on_progress, |batch, cache| {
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
        return Err(anyhow!("history delivery rejected cached replay"));
    }
    let mut replay_seen = HashSet::new();
    for envelope in &cached_replay {
        remember_replay(&mut replay_seen, envelope);
    }
    let mut discovery = DiscoverySnapshot::from(cached_replay);
    let mut scanned = 0usize;
    let mut replay_delivered = 0u64;

    let mut state_delivered = 0usize;
    let mut before = snapshot_watermark.saturating_add(1);
    let mut page = first;
    loop {
        super::validate_snapshot_page(&page, &store_id, snapshot_watermark, before)?;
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
        let next_before = page.items.last().map(|item| item.cursor).unwrap_or(before);
        if !page.has_more {
            break;
        }
        anyhow::ensure!(next_before < before, "map snapshot made no cursor progress");
        before = next_before;
        page = transport.fetch_state_page(before).await?;
    }
    let state_scanned = scanned;
    log::info!(
        "Current map state delivered state_items={} delivered={} cursor={} cached_cursor={:?}",
        state_scanned,
        state_delivered,
        snapshot_watermark,
        cache_cursor
    );

    let mut history_items = 0usize;
    let mut after = cache_cursor.unwrap_or(0);
    let mut total = state_scanned as u64;
    if after < snapshot_watermark {
        let mut history = transport
            .fetch_plain_page(after, snapshot_watermark.saturating_add(1), false)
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
                return Err(anyhow!("map history catch-up delivery rejected"));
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
            history = transport
                .fetch_plain_page(after, snapshot_watermark.saturating_add(1), true)
                .await?;
        }
    }

    let mut after = snapshot_watermark;
    let mut delta = transport.fetch_all_page(after, 0, false).await?;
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
            return Err(anyhow!("map catch-up delivery rejected"));
        }
        let next_after = delta.items.last().map(|item| item.cursor).unwrap_or(after);
        if !delta.has_more {
            break;
        }
        anyhow::ensure!(next_after > after, "map catch-up made no cursor progress");
        after = next_after;
        delta = transport
            .fetch_all_page(after, delta_watermark.saturating_add(1), true)
            .await?;
    }
    log::info!(
        "History sync complete state_items={} history_items={} delta_items={} delivered={} cursor={}",
        state_scanned,
        history_items,
        delta_items,
        replay_delivered,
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

pub async fn fetch_history_page(
    transport: &TransportClient,
    request: FetchRequest,
) -> Result<FetchPage> {
    if request.current_state_only {
        return call_fetch(
            &transport.fetch_fn,
            request.after_cursor,
            request.before_cursor,
            request.limit,
            request.max_bytes,
            request.newest_first,
            true,
            request.exclude_retained_state_history,
            request.retained_state_only,
            request.exclude_state,
            request.skip_message_count,
        )
        .await;
    }
    transport
        .fetch_page(
            request.after_cursor,
            request.before_cursor,
            request.newest_first,
            request.skip_message_count,
        )
        .await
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

struct DiscoverySnapshot {
    positions: HashMap<String, usize>,
    entries: Vec<DiscoverySnapshotEntry>,
}

struct DiscoverySnapshotEntry {
    envelope: Envelope,
    active_keys: usize,
}

impl Default for DiscoverySnapshot {
    fn default() -> Self {
        Self {
            positions: HashMap::new(),
            entries: Vec::new(),
        }
    }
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
    (js_sys::Date::now() / 1000.0) as u64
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

fn get_function(transport: &JsValue, name: &str) -> Result<Function> {
    let value = Reflect::get(transport, &JsValue::from_str(name))
        .map_err(|error| anyhow!("transport.{name} missing: {error:?}"))?;
    value
        .dyn_into::<Function>()
        .map_err(|_| anyhow!("transport.{name} is not a function"))
}

async fn await_maybe_promise(value: JsValue) -> Result<JsValue> {
    if value.is_instance_of::<Promise>() {
        let promise: Promise = value.unchecked_into();
        wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|error| anyhow!("promise rejected: {error:?}"))
    } else {
        Ok(value)
    }
}

async fn call_send(send_fn: &Function, bytes: Vec<u8>) -> Result<()> {
    let array = Uint8Array::from(bytes.as_slice());
    let result = send_fn
        .call1(&JsValue::NULL, &array)
        .map_err(|error| anyhow!("send call failed: {error:?}"))?;
    await_maybe_promise(result).await?;
    Ok(())
}

async fn call_fetch(
    fetch_fn: &Function,
    after_cursor: u64,
    before_cursor: u64,
    limit: u32,
    max_bytes: u32,
    newest_first: bool,
    current_state_only: bool,
    exclude_retained_state_history: bool,
    retained_state_only: bool,
    exclude_state: bool,
    skip_message_count: bool,
) -> Result<FetchPage> {
    let request = Object::new();
    set(
        &request,
        "afterCursor",
        JsValue::from_f64(after_cursor as f64),
    )?;
    set(
        &request,
        "beforeCursor",
        JsValue::from_f64(before_cursor as f64),
    )?;
    set(&request, "limit", JsValue::from_f64(limit as f64))?;
    set(&request, "maxBytes", JsValue::from_f64(max_bytes as f64))?;
    set(&request, "newestFirst", JsValue::from_bool(newest_first))?;
    set(
        &request,
        "currentStateOnly",
        JsValue::from_bool(current_state_only),
    )?;
    set(
        &request,
        "excludeRetainedStateHistory",
        JsValue::from_bool(exclude_retained_state_history),
    )?;
    set(
        &request,
        "retainedStateOnly",
        JsValue::from_bool(retained_state_only),
    )?;
    set(&request, "excludeState", JsValue::from_bool(exclude_state))?;
    set(
        &request,
        "skipMessageCount",
        JsValue::from_bool(skip_message_count),
    )?;
    set(
        &request,
        "senderScopedState",
        JsValue::from_bool(current_state_only),
    )?;

    let result = fetch_fn
        .call1(&JsValue::NULL, &request)
        .map_err(|error| anyhow!("fetch call failed: {error:?}"))?;
    let result = await_maybe_promise(result).await?;
    parse_fetch_page(&result)
}

fn set(target: &Object, key: &str, value: JsValue) -> Result<()> {
    Reflect::set(target, &JsValue::from_str(key), &value)
        .map_err(|error| anyhow!("failed to set {key}: {error:?}"))?;
    Ok(())
}

fn get(value: &JsValue, key: &str) -> Result<JsValue> {
    Reflect::get(value, &JsValue::from_str(key))
        .map_err(|error| anyhow!("{key} missing: {error:?}"))
}

fn get_string(value: &JsValue, key: &str) -> Result<String> {
    get(value, key)?
        .as_string()
        .ok_or_else(|| anyhow!("{key} is not a string"))
}

fn get_u64(value: &JsValue, key: &str) -> Result<u64> {
    get(value, key)?
        .as_f64()
        .map(|number| number as u64)
        .ok_or_else(|| anyhow!("{key} is not a number"))
}

fn get_bool(value: &JsValue, key: &str) -> Result<bool> {
    Ok(get(value, key)?.as_bool().unwrap_or(false))
}

fn get_bytes(value: &JsValue, key: &str) -> Result<Vec<u8>> {
    let raw = get(value, key)?;
    let array: Uint8Array = raw
        .dyn_into()
        .map_err(|_| anyhow!("{key} is not a byte array"))?;
    Ok(array.to_vec())
}

fn parse_fetch_page(value: &JsValue) -> Result<FetchPage> {
    let store_id = get_string(value, "storeId")?;
    let high_watermark = get_u64(value, "highWatermark")?;
    let message_count = get(value, "messageCount")
        .ok()
        .and_then(|value| value.as_f64())
        .map_or(0, |value| value as u64);
    let has_more = get_bool(value, "hasMore")?;
    let items_value = get(value, "items")?;
    let items_array: Array = items_value
        .dyn_into()
        .map_err(|_| anyhow!("items is not an array"))?;

    let mut items = Vec::with_capacity(items_array.length() as usize);
    for entry in items_array.iter() {
        let cursor = get_u64(&entry, "cursor")?;
        let bytes = get_bytes(&entry, "bytes")?;
        let envelope = Envelope::decode(bytes.as_slice()).ok();
        items.push(StoredEnvelope { cursor, envelope });
    }

    Ok(FetchPage {
        store_id,
        high_watermark,
        message_count,
        items,
        has_more,
        current_state_only: get(value, "currentStateOnly")
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false),
    })
}
