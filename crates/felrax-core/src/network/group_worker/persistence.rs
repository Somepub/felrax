use crate::profile::ProfileStoreHandle;
use web_time::{Duration, Instant};

const PERSIST_INTERVAL: Duration = Duration::from_millis(250);

pub(super) struct ProfilePersistence {
    dirty: bool,
    last_save: Instant,
}

impl ProfilePersistence {
    pub(super) fn new() -> Self {
        Self {
            dirty: false,
            last_save: Instant::now(),
        }
    }

    pub(super) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub(super) fn flush(&mut self, profile_store: &ProfileStoreHandle, force: bool) {
        if self.dirty && (force || self.last_save.elapsed() >= PERSIST_INTERVAL) {
            profile_store.save();
            self.last_save = Instant::now();
            self.dirty = false;
        }
    }
}
