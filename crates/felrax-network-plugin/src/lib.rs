//! Adapters that connect Felrax network transports to a host runtime.
//! History work is tagged with both host and stream generations so results
//! from a disconnected transport cannot overwrite the active replay state. A
//! replay cursor is persisted only after the host accepts the completed sync;
//! rejected delivery leaves the prior cursor available for retry.

#[cfg(not(target_arch = "wasm32"))]
mod native_runtime;
#[cfg(target_arch = "wasm32")]
mod wasm_runtime;

use felrax_network_engine::proto::message::{Envelope, ReplayCache};

#[cfg(not(target_arch = "wasm32"))]
pub use native_runtime::NetworkRuntime;

#[cfg(target_arch = "wasm32")]
pub use wasm_runtime::NetworkRuntime;

#[cfg(not(target_arch = "wasm32"))]
fn spawn_task(future: impl std::future::Future<Output = ()> + Send + 'static) {
    tokio::spawn(future);
}

#[cfg(target_arch = "wasm32")]
fn spawn_task(future: impl std::future::Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(future);
}

const PENDING_LIVE_CAPACITY: usize = 8_192;

#[cfg(not(target_arch = "wasm32"))]
async fn wait_history_retry() {
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
}

#[cfg(target_arch = "wasm32")]
async fn wait_history_retry() {
    gloo_timers::future::TimeoutFuture::new(1_000).await;
}

#[cfg(not(target_arch = "wasm32"))]
/// Receives network events and forwards them to the host runtime.
pub trait RuntimeSink: Send + Sync + 'static {
    /// Deliver one decoded envelope. Return `true` when the host accepted it.
    fn deliver(&self, envelope: Envelope, source: DeliverySource) -> bool;
    /// Report that a new transport stream generation is connected.
    fn stream_connected(&self, generation: u64);
    /// Report that the specified transport stream generation disconnected.
    fn stream_disconnected(&self, generation: u64);
    /// Report completion of retained history synchronization.
    fn history_sync_complete(&self, _stats: HistorySyncStats, _cache: ReplayCache) {}
    /// Deliver a group of envelopes; returns `true` only if every envelope was accepted.
    fn deliver_batch(&self, envelopes: Vec<Envelope>, source: DeliverySource) -> bool {
        let mut accepted = true;
        for envelope in envelopes {
            accepted &= self.deliver(envelope, source);
        }
        accepted
    }
}

#[cfg(target_arch = "wasm32")]
/// Receives network events and forwards them to the browser host runtime.
pub trait RuntimeSink: 'static {
    /// Deliver one decoded envelope. Return `true` when the host accepted it.
    fn deliver(&self, envelope: Envelope, source: DeliverySource) -> bool;
    /// Report that a new transport stream generation is connected.
    fn stream_connected(&self, generation: u64);
    /// Report that the specified transport stream generation disconnected.
    fn stream_disconnected(&self, generation: u64);
    /// Report completion of retained history synchronization.
    fn history_sync_complete(&self, _stats: HistorySyncStats, _cache: ReplayCache) {}
    /// Change the persistence key used by the next retained-history sync.
    fn replay_checkpoint_scope_changed(&self, _scope: &str) {}
    /// Deliver a group of envelopes; returns `true` only if every envelope was accepted.
    fn deliver_batch(&self, envelopes: Vec<Envelope>, source: DeliverySource) -> bool {
        let mut accepted = true;
        for envelope in envelopes {
            accepted &= self.deliver(envelope, source);
        }
        accepted
    }
}

#[derive(Debug, Clone, Copy, Default)]
/// Counts the records processed during one retained-history synchronization.
pub struct HistorySyncStats {
    /// Number of records scanned from the server.
    pub scanned: u64,
    /// Total records reported by the server for the synchronization.
    pub total: u64,
    /// Cursor reached after processing this synchronization.
    pub cursor: u64,
    /// Records delivered from the local replay cache.
    pub cached_delivered: u64,
    /// Records delivered directly from server history.
    pub replay_delivered: u64,
    /// Records skipped because they were filtered.
    pub filtered: u64,
    /// Server-reported total across available history.
    pub server_total: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
/// Identifies how an envelope reached the host runtime.
pub enum DeliverySource {
    /// Received from the live transport stream.
    Stream = 0,
    /// Read from retained server history.
    History = 1,
    /// Restored from the local replay cache.
    Cache = 2,
    /// Sent as transport or synchronization control data.
    Control = 3,
    /// Read from route history.
    RouteHistory = 4,
    /// Included in a state snapshot.
    Snapshot = 5,
    /// Read from an archive.
    Archive = 6,
}

impl DeliverySource {
    /// Return the stable string identifier used by host-side event metadata.
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::History => "history",
            Self::Cache => "cache",
            Self::Control => "control",
            Self::RouteHistory => "route-history",
            Self::Snapshot => "snapshot",
            Self::Archive => "archive",
        }
    }
}
