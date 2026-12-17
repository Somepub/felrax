use super::discovery::{
    DiscoverySnapshot, compact_discovery, history_replay, is_discovery, remember_replay,
};
use super::fetch::{fetch_page, fetch_page_with_filter, fetch_snapshot_page};
use super::{
    HistoryBatchSync, HistoryFilter, HistorySync, SNAPSHOT_DELIVERY_BATCH, TransportConfig,
    configured_endpoint,
};
use crate::proto::message::{Envelope, ReplayCache, felrax_bus_client::FelraxBusClient};
use crate::transport::{REPLAY_CACHE_SCHEMA_VERSION, validate_fetch_page, validate_snapshot_page};
use anyhow::{Context, Result};
use prost::Message as _;
use std::{collections::HashSet, time::Instant};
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
                validate_fetch_page(&page, &store_id, high_watermark, after)?;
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
        validate_fetch_page(&page, &store_id, high_watermark, after)?;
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
                validate_fetch_page(&page, &store_id, high_watermark, after)?;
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
        validate_fetch_page(&page, &store_id, high_watermark, after)?;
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
        validate_snapshot_page(&page, &store_id, snapshot_watermark, snapshot_before)?;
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
            validate_fetch_page(&history, &store_id, snapshot_watermark, after)?;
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
        validate_fetch_page(&delta, &store_id, delta_watermark, after)?;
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
