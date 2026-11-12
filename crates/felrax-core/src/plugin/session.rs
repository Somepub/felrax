//! Plugin session subscriptions, bounded event queues, ownership, and wake signals.

use super::{PluginEventContext, PluginEventEnvelope, PluginObjectPersistence};
use crossbeam_channel::Receiver;
use parking_lot::{Condvar, Mutex};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use web_time::Instant;

#[derive(Debug, Default)]
/// Wake generation for event waiters; unrelated to plugin event or server cursors.
pub(super) struct EventSignal {
    generation: AtomicU64,
    wait_lock: Mutex<()>,
    changed: Condvar,
}

impl EventSignal {
    pub(super) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub(super) fn notify(&self) {
        self.generation.fetch_add(1, Ordering::Release);
        self.changed.notify_all();
    }

    pub(super) fn wait_for_change(&self, observed: u64, timeout: std::time::Duration) -> bool {
        if self.generation() != observed {
            return true;
        }
        let mut guard = self.wait_lock.lock();
        if self.generation() != observed {
            return true;
        }
        self.changed.wait_for(&mut guard, timeout);
        self.generation() != observed
    }
}

#[derive(Debug, Clone)]
pub(super) struct PluginPolicy {
    pub(super) capabilities: BTreeSet<String>,
    pub(super) token: Option<String>,
}

#[derive(Debug)]
pub(super) struct Session {
    pub(super) plugin_id: String,
    pub(super) capabilities: BTreeSet<String>,
    pub(super) groups: bool,
    pub(super) map_objects: bool,
    pub(super) network: bool,
    pub(super) presence: bool,
    pub(super) discovery: bool,
    pub(super) network_events: Option<Receiver<Vec<u8>>>,
    pub(super) event_signal: Arc<EventSignal>,
    pub(super) events: VecDeque<PluginEventEnvelope>,
    pub(super) dropped: u64,
    pub(super) connected_at: u64,
    pub(super) last_seen: u64,
    pub(super) last_seen_at: Instant,
}

#[derive(Debug, Clone)]
pub(super) struct OwnedObject {
    pub(super) plugin_id: String,
    pub(super) session_id: u64,
    pub(super) persistence: PluginObjectPersistence,
}

#[derive(Debug)]
pub(super) struct PublicationOperation {
    pub(super) context: PluginEventContext,
    pub(super) pending_groups: BTreeSet<super::GroupId>,
}
