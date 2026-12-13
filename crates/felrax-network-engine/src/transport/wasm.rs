//! WebAssembly network transport and history synchronization.

mod client;
mod discovery;
mod history;

pub use history::{
    fetch_history_page, sync_history, sync_history_streaming, sync_map_state_streaming,
};

use crate::proto::message::{Envelope, ReplayCache};
use js_sys::Function;
use prost::Message as _;
use std::collections::HashSet;

const FETCH_PAGE_SIZE: u32 = 256;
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

enum FetchAdapter {
    Protobuf(Function),
    Object(Function),
}

pub struct TransportClient {
    fetch: FetchAdapter,
    send_fn: Function,
}
