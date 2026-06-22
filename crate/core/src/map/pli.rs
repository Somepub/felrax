use std::{
    collections::HashMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use parking_lot::RwLock;

const STALE_AFTER_SECS: u64 = 60;
const REMOVE_AFTER_SECS: u64 = 180;

#[derive(Debug, Clone)]
pub struct PliLocationUpdate {
    pub uid: String,
    pub callsign: String,
    pub lat: f64,
    pub lon: f64,
    pub ts: u64,
}

#[derive(Debug, Clone)]
pub struct PliRecord {
    pub uid: String,
    pub callsign: String,
    pub lat: f64,
    pub lon: f64,
    pub ts: u64,
    pub stale: bool,
    pub unread: bool,
}

#[derive(Debug, Clone)]
pub struct PliTickResult {
    pub stale_changed: Vec<(String, bool)>,
    pub removed: Vec<String>,
}

impl PliTickResult {
    pub fn empty() -> Self {
        Self {
            stale_changed: Vec::new(),
            removed: Vec::new(),
        }
    }

    pub fn changed(&self) -> bool {
        !self.stale_changed.is_empty() || !self.removed.is_empty()
    }
}

#[derive(Default, Debug, Clone)]
pub struct PliState {
    entries: HashMap<String, PliRecord>,
}

pub type PliStateHandle = Arc<RwLock<PliState>>;

impl PliState {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    pub fn entries(&self) -> &HashMap<String, PliRecord> {
        &self.entries
    }

    pub fn get(&self, uid: &str) -> Option<&PliRecord> {
        self.entries.get(uid)
    }

    pub fn get_mut(&mut self, uid: &str) -> Option<&mut PliRecord> {
        self.entries.get_mut(uid)
    }

    pub fn remove(&mut self, uid: &str) -> bool {
        self.entries.remove(uid).is_some()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn upsert_location(&mut self, update: &PliLocationUpdate) -> PliRecord {
        let entry = self
            .entries
            .entry(update.uid.clone())
            .or_insert_with(|| PliRecord {
                uid: update.uid.clone(),

                callsign: update.callsign.clone(),

                lat: update.lat,

                lon: update.lon,

                ts: update.ts,

                stale: false,

                unread: false,
            });

        entry.callsign = update.callsign.clone();

        entry.lat = update.lat;

        entry.lon = update.lon;

        entry.ts = update.ts;

        entry.stale = false;

        entry.clone()
    }

    pub fn set_unread(&mut self, uid: &str, unread: bool) -> bool {
        let Some(entry) = self.entries.get_mut(uid) else {
            return false;
        };

        if entry.unread == unread {
            return false;
        }

        entry.unread = unread;

        true
    }

    pub fn tick(&mut self) -> PliTickResult {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();

        let mut result = PliTickResult::empty();

        let mut remove = Vec::new();

        for (uid, entry) in self.entries.iter_mut() {
            let age = now.saturating_sub(entry.ts);

            let stale = age >= STALE_AFTER_SECS;

            if stale != entry.stale {
                entry.stale = stale;

                result.stale_changed.push((uid.clone(), stale));
            }

            if age >= REMOVE_AFTER_SECS {
                remove.push(uid.clone());
            }
        }

        for uid in &remove {
            self.entries.remove(uid);
        }

        result.removed = remove;

        result
    }

    pub fn all(&self) -> impl Iterator<Item = &PliRecord> {
        self.entries.values()
    }
}
