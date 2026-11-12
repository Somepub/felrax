//! Persistence diagnostics for the map model.

use std::sync::atomic::{AtomicU64, AtomicUsize};

#[derive(Default)]
pub(crate) struct CacheMetrics {
    pub(crate) pending: AtomicUsize,
    pub(crate) last_flush_ms: AtomicU64,
}

#[derive(Clone, Copy, Default)]
pub struct LocalPersistenceSnapshot {
    pub pending: usize,
    pub last_flush_ms: u64,
}
