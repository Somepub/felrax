use crate::felrax_message::Pli as ProtoPli;
use egui::ahash::{HashMap, HashMapExt as _};
use parking_lot::RwLock;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const STALE_SECS: u64 = 15 * 60;
const REMOVE_SECS: u64 = 30 * 60;
const TICK_INTERVAL_SECS: u64 = 10;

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
    pub ts: u64,
    pub stale: bool,
    pub unread: bool,
}

#[derive(Debug, Default)]
pub struct PliTickResult {
    pub stale_changed: Vec<(String, bool)>,
    pub removed: Vec<String>,
}

pub struct PliState {
    pub entries: HashMap<String, PliRecord>,
    last_seen: HashMap<String, Instant>,
    last_tick: Instant,
}

pub type PliHandle = Arc<RwLock<PliState>>;

impl PliState {
    pub fn new() -> Self {
        let past = Instant::now()
            .checked_sub(Duration::from_secs(TICK_INTERVAL_SECS + 1))
            .unwrap_or_else(Instant::now);

        Self {
            entries: HashMap::new(),
            last_seen: HashMap::new(),
            last_tick: past,
        }
    }

    pub fn upsert_location(&mut self, update: &PliLocationUpdate) -> PliRecord {
        self.last_seen.insert(update.uid.clone(), Instant::now());

        let unread = self
            .entries
            .get(&update.uid)
            .map(|entry| entry.unread)
            .unwrap_or(false);

        let record = PliRecord {
            uid: update.uid.clone(),
            callsign: update.callsign.clone(),
            ts: update.ts,
            stale: false,
            unread,
        };

        self.entries.insert(update.uid.clone(), record.clone());

        record
    }

    pub fn set_unread(&mut self, uid: &str, unread: bool) -> bool {
        let Some(record) = self.entries.get_mut(uid) else {
            return false;
        };

        if record.unread == unread {
            return false;
        }

        record.unread = unread;
        true
    }

    pub fn callsign_for(&self, uid: &str) -> Option<String> {
        self.entries.get(uid).map(|entry| entry.callsign.clone())
    }

    pub fn proto_entry(&self, uid: &str) -> Option<ProtoPli> {
        self.entries.get(uid).map(|entry| ProtoPli {
            uid: entry.uid.clone(),
            callsign: entry.callsign.clone(),
            ts: entry.ts,
        })
    }

    pub fn tick(&mut self) -> PliTickResult {
        if self.last_tick.elapsed().as_secs() < TICK_INTERVAL_SECS {
            return PliTickResult::default();
        }

        self.last_tick = Instant::now();

        let now = Instant::now();
        let stale_threshold = Duration::from_secs(STALE_SECS);
        let remove_threshold = Duration::from_secs(REMOVE_SECS);

        let mut result = PliTickResult::default();

        let to_remove: Vec<String> = self
            .last_seen
            .iter()
            .filter(|(_, last)| now.duration_since(**last) >= remove_threshold)
            .map(|(uid, _)| uid.clone())
            .collect();

        for uid in to_remove {
            self.last_seen.remove(&uid);
            self.entries.remove(&uid);
            result.removed.push(uid);
        }

        for (uid, last) in &self.last_seen {
            let Some(record) = self.entries.get_mut(uid) else {
                continue;
            };

            let new_stale = now.duration_since(*last) >= stale_threshold;

            if record.stale != new_stale {
                record.stale = new_stale;
                result.stale_changed.push((uid.clone(), new_stale));
            }
        }

        result
    }
}
