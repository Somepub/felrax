//! Native and WebAssembly transport implementations.

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod wasm;

use crate::proto::message::{FetchPage, ReplayCache};

#[cfg(not(target_arch = "wasm32"))]
pub use native::{
    HistoryBatchSync, HistoryFilter, HistorySync, ReplayCacheStore, TransportClient,
    TransportConfig, default_replay_cache_store, fetch_history_page, ordered_replay, sync_history,
    sync_history_streaming_with_config, sync_history_with_config,
    sync_map_state_streaming_with_config, sync_retained_state_history_streaming_with_config,
};

#[cfg(target_arch = "wasm32")]
pub use wasm::{
    HistoryBatchSync, HistorySync, ReplayCacheStore, TransportClient, default_replay_cache_store,
    fetch_history_page, ordered_replay, sync_history, sync_history_streaming,
    sync_map_state_streaming,
};

/// Current local replay-checkpoint schema.
pub const REPLAY_CACHE_SCHEMA_VERSION: u32 = 1;

/// Return whether a persisted replay checkpoint uses the current schema.
pub fn replay_cache_is_current(cache: &ReplayCache) -> bool {
    cache.discovery_schema_version == REPLAY_CACHE_SCHEMA_VERSION
}

pub(crate) fn validate_fetch_page(
    page: &FetchPage,
    store_id: &str,
    minimum_high_watermark: u64,
    after_cursor: u64,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        page.store_id == store_id,
        "server store changed during history fetch"
    );
    anyhow::ensure!(
        page.high_watermark >= minimum_high_watermark,
        "server history high watermark moved backwards"
    );
    if let (Some(first), Some(last)) = (page.items.first(), page.items.last()) {
        anyhow::ensure!(
            first.cursor <= last.cursor,
            "server returned history cursors out of order"
        );
        anyhow::ensure!(
            first.cursor > after_cursor,
            "server returned a history cursor at or before the requested cursor"
        );
        anyhow::ensure!(
            last.cursor <= minimum_high_watermark,
            "server returned a cursor beyond the requested history watermark"
        );
    }
    Ok(())
}

pub(crate) fn validate_snapshot_page(
    page: &FetchPage,
    store_id: &str,
    minimum_high_watermark: u64,
    before_cursor: u64,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        page.store_id == store_id,
        "server store changed during current-state fetch"
    );
    anyhow::ensure!(
        page.high_watermark >= minimum_high_watermark,
        "server history high watermark moved backwards"
    );
    if let (Some(first), Some(last)) = (page.items.first(), page.items.last()) {
        anyhow::ensure!(
            first.cursor >= last.cursor,
            "server returned current-state cursors out of order"
        );
        anyhow::ensure!(
            first.cursor < before_cursor,
            "server returned a current-state cursor at or beyond the requested cursor"
        );
        anyhow::ensure!(
            last.cursor > 0,
            "server returned a current-state cursor at or before the beginning"
        );
        anyhow::ensure!(
            first.cursor <= minimum_high_watermark,
            "server returned a current-state cursor beyond the requested watermark"
        );
    }
    Ok(())
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportCapabilities {
    pub ordered: bool,
    pub reliable: bool,
    pub history_backed: bool,
}

impl TransportCapabilities {
    pub const fn history_stream() -> Self {
        Self {
            ordered: true,
            reliable: true,
            history_backed: true,
        }
    }

    pub const fn best_effort() -> Self {
        Self {
            ordered: false,
            reliable: false,
            history_backed: false,
        }
    }
}
