use super::pli::PliLocationUpdate;
use parking_lot::RwLock;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex as StdMutex},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::platform::secure_storage;

#[cfg(not(target_arch = "wasm32"))]
use zeroize::Zeroizing;

const MAX_POINTS_PER_TRACK: usize = 10_000;
const MAX_TRACKS: usize = 256;
const MAX_TOTAL_POINTS: usize = 200_000;
const ROUTE_FLUSH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RoutePoint {
    pub latitude: f64,
    pub longitude: f64,
    pub timestamp: u64,
    pub received_at: u64,
    #[serde(default)]
    pub source: RoutePointSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RoutePointSource {
    Local,
    Live,
    History,
    Cache,
}

impl Default for RoutePointSource {
    fn default() -> Self {
        Self::Live
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RouteTrack {
    pub uid: String,
    pub callsign: String,
    points: Vec<RoutePoint>,
}

impl RouteTrack {
    pub fn points(&self) -> &[RoutePoint] {
        &self.points
    }

    pub fn start_time(&self) -> Option<u64> {
        self.points.first().map(|point| point.timestamp)
    }

    pub fn end_time(&self) -> Option<u64> {
        self.points.last().map(|point| point.timestamp)
    }

    pub fn duration_seconds(&self) -> u64 {
        self.start_time()
            .zip(self.end_time())
            .map_or(0, |(start, end)| end.saturating_sub(start))
    }

    pub fn distance_meters(&self) -> f64 {
        self.points
            .windows(2)
            .map(|pair| distance_meters(pair[0], pair[1]))
            .sum()
    }
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct RouteState {
    tracks: HashMap<String, RouteTrack>,
}

pub type RouteStateHandle = Arc<RwLock<RouteState>>;

const ROUTE_HISTORY_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct PersistedRouteHistory {
    schema_version: u32,
    state: RouteState,
}

pub struct RouteHistoryStore {
    #[cfg(not(target_arch = "wasm32"))]
    path: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Arc<(StdMutex<bool>, Condvar)>,
    #[cfg(not(target_arch = "wasm32"))]
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<std::thread::JoinHandle<()>>,
}

impl RouteHistoryStore {
    pub fn open(
        data_dir: Option<PathBuf>,
        persistent: bool,
        state: RouteStateHandle,
    ) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = persistent
                .then_some(data_dir)
                .flatten()
                .map(|dir| dir.join("pli-routes.encfx"));
            let pending = Arc::new((StdMutex::new(false), Condvar::new()));
            let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let worker = path.as_ref().map(|path| {
                let pending = Arc::clone(&pending);
                let shutdown = Arc::clone(&shutdown);
                let state = Arc::clone(&state);
                let path = path.clone();
                std::thread::Builder::new()
                    .name("felrax-route-persistence".to_owned())
                    .spawn(move || route_writer_loop(path, state, pending, shutdown))
                    .ok()
            }).flatten();
            return Self { path, pending, shutdown, worker };
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = (data_dir, persistent, state);
            Self {}
        }
    }

    pub fn restore(&self, state: &mut RouteState) {
        #[cfg(not(target_arch = "wasm32"))]
        let Some(path) = &self.path else { return; };

        #[cfg(not(target_arch = "wasm32"))]
        match load_route_history(path) {
            Ok(persisted) if persisted.schema_version == ROUTE_HISTORY_SCHEMA_VERSION => {
                *state = persisted.state;
                state.enforce_limits();
                log::debug!(
                    "Restored route history tracks={} points={}",
                    state.tracks.len(),
                    state.tracks.values().map(|track| track.points.len()).sum::<usize>()
                );
            }
            Ok(persisted) => log::warn!(
                "Ignoring unsupported route history schema={} expected={ROUTE_HISTORY_SCHEMA_VERSION}",
                persisted.schema_version
            ),
            Err(error) if !error.contains("not found") => {
                let backup = path.with_extension("encfx.bak");
                match load_route_history(&backup) {
                    Ok(persisted) if persisted.schema_version == ROUTE_HISTORY_SCHEMA_VERSION => {
                        *state = persisted.state;
                        state.enforce_limits();
                        log::warn!("Recovered route history from {}", backup.display());
                    }
                    Err(backup_error) if !backup_error.contains("not found") => log::warn!(
                        "Unable to restore route history (primary: {}; backup: {})",
                        error, backup_error
                    ),
                    _ => log::warn!("Unable to restore route history: {error}"),
                }
            }
            _ => {}
        }
    }

    pub fn queue(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.path.is_some() {
            let (pending, wake) = &*self.pending;
            if let Ok(mut dirty) = pending.lock() {
                *dirty = true;
                wake.notify_one();
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for RouteHistoryStore {
    fn drop(&mut self) {
        self.shutdown.store(true, std::sync::atomic::Ordering::Release);
        self.pending.1.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn load_route_history(path: &std::path::Path) -> Result<PersistedRouteHistory, String> {
    let protected = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let plaintext = secure_storage::unprotect(&protected)
        .map_err(|error| format!("unable to decrypt {}: {error}", path.display()))?;
    let plaintext = Zeroizing::new(plaintext);
    serde_json::from_slice(&plaintext)
        .map_err(|error| format!("invalid route history {}: {error}", path.display()))
}

#[cfg(not(target_arch = "wasm32"))]
fn route_writer_loop(
    path: PathBuf,
    state: RouteStateHandle,
    pending: Arc<(StdMutex<bool>, Condvar)>,
    shutdown: Arc<std::sync::atomic::AtomicBool>,
) {
    loop {
        let dirty = {
            let (lock, wake) = &*pending;
            let mut dirty = match lock.lock() { Ok(value) => value, Err(_) => return };
            while !*dirty && !shutdown.load(std::sync::atomic::Ordering::Acquire) {
                dirty = match wake.wait(dirty) { Ok(value) => value, Err(_) => return };
            }
            if !*dirty && shutdown.load(std::sync::atomic::Ordering::Acquire) { break; }
            *dirty = false;
            true
        };
        if !dirty { continue; }
        std::thread::sleep(ROUTE_FLUSH_INTERVAL);
        let snapshot = {
            let (lock, _) = &*pending;
            if let Ok(mut dirty) = lock.lock() {
                if *dirty { *dirty = false; }
            }
            PersistedRouteHistory { schema_version: ROUTE_HISTORY_SCHEMA_VERSION, state: state.read().clone() }
        };
        if let Err(error) = write_route_history(&path, &snapshot) {
            log::error!("Unable to save route history {}: {error}", path.display());
        }
        if shutdown.load(std::sync::atomic::Ordering::Acquire) {
            break;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write_route_history(path: &std::path::Path, snapshot: &PersistedRouteHistory) -> Result<(), String> {
    let json = serde_json::to_vec(snapshot).map_err(|error| format!("serialize: {error}"))?;
    let protected = secure_storage::protect(&json).map_err(|error| format!("encrypt: {error}"))?;
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).map_err(|error| format!("create directory: {error}"))?; }
    let temporary = path.with_extension("encfx.tmp");
    let backup = path.with_extension("encfx.bak");
    std::fs::write(&temporary, protected).map_err(|error| format!("write temp: {error}"))?;
    if path.exists() { let _ = std::fs::remove_file(&backup); std::fs::rename(path, &backup).map_err(|error| format!("backup old file: {error}"))?; }
    if let Err(error) = std::fs::rename(&temporary, path) {
        if backup.exists() { let _ = std::fs::rename(&backup, path); }
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("install snapshot: {error}"));
    }
    Ok(())
}

impl Default for RouteHistoryStore {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        { Self { path: None, pending: Arc::new((StdMutex::new(false), Condvar::new())), shutdown: Arc::new(std::sync::atomic::AtomicBool::new(false)), worker: None } }
        #[cfg(target_arch = "wasm32")]
        { Self {} }
    }
}

impl RouteState {
    pub fn tracks(&self) -> impl Iterator<Item = &RouteTrack> {
        self.tracks.values()
    }

    pub fn get(&self, uid: &str) -> Option<&RouteTrack> {
        self.tracks.get(uid)
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
    }

    fn enforce_limits(&mut self) {
        for track in self.tracks.values_mut() {
            if track.points.len() > MAX_POINTS_PER_TRACK {
                let excess = track.points.len() - MAX_POINTS_PER_TRACK;
                track.points.drain(..excess);
            }
        }
        if self.tracks.len() > MAX_TRACKS {
            let mut tracks = self
                .tracks
                .iter()
                .map(|(uid, track)| (uid.clone(), track.end_time().unwrap_or_default()))
                .collect::<Vec<_>>();
            tracks.sort_by_key(|(_, end)| *end);
            for (uid, _) in tracks.into_iter().take(self.tracks.len() - MAX_TRACKS) {
                self.tracks.remove(&uid);
            }
        }
        let total_points = self
            .tracks
            .values()
            .map(|track| track.points.len())
            .sum::<usize>();
        if total_points <= MAX_TOTAL_POINTS {
            return;
        }
        let mut excess = total_points - MAX_TOTAL_POINTS;
        while excess > 0 {
            let Some(oldest_uid) = self
                .tracks
                .iter()
                .filter(|(_, track)| !track.points.is_empty())
                .min_by_key(|(_, track)| track.start_time().unwrap_or_default())
                .map(|(uid, _)| uid.clone())
            else {
                break;
            };
            let Some(track) = self.tracks.get_mut(&oldest_uid) else {
                break;
            };
            let remove = excess.min(track.points.len());
            track.points.drain(..remove);
            excess -= remove;
        }
        self.tracks.retain(|_, track| !track.points.is_empty());
    }

    pub fn record_with_source(&mut self, update: &PliLocationUpdate, source: RoutePointSource) {
        self.record_internal(update, source);
    }

    pub fn record(&mut self, update: &PliLocationUpdate) {
        self.record_internal(update, RoutePointSource::Live);
    }

    fn record_internal(&mut self, update: &PliLocationUpdate, source: RoutePointSource) {
        if !update.lat.is_finite()
            || !update.lon.is_finite()
            || !(-90.0..=90.0).contains(&update.lat)
            || !(-180.0..=180.0).contains(&update.lon)
        {
            return;
        }

        let track = self
            .tracks
            .entry(update.uid.clone())
            .or_insert_with(|| RouteTrack {
                uid: update.uid.clone(),
                callsign: update.callsign.clone(),
                points: Vec::new(),
            });
        if !update.callsign.trim().is_empty() {
            track.callsign.clone_from(&update.callsign);
        }

        let point = RoutePoint {
            latitude: update.lat,
            longitude: update.lon,
            timestamp: update.ts,
            received_at: update.received_at,
            source,
        };
        let index = track
            .points
            .binary_search_by_key(&point.timestamp, |existing| existing.timestamp)
            .unwrap_or_else(|index| index);
        if let Some(existing) = track.points.get(index)
            && existing.timestamp == point.timestamp
        {
            if existing.latitude == point.latitude && existing.longitude == point.longitude {
                return;
            }
            track.points[index] = point;
            return;
        }
        track.points.insert(index, point);
        if track.points.len() > MAX_POINTS_PER_TRACK {
            let excess = track.points.len() - MAX_POINTS_PER_TRACK;
            track.points.drain(..excess);
        }

        if self.tracks.len() > MAX_TRACKS {
            if let Some(oldest_uid) = self
                .tracks
                .iter()
                .filter(|(uid, _)| *uid != &update.uid)
                .min_by_key(|(_, track)| track.end_time().unwrap_or_default())
                .map(|(uid, _)| uid.clone())
            {
                self.tracks.remove(&oldest_uid);
            }
        }
        self.enforce_limits();
    }
}

fn distance_meters(a: RoutePoint, b: RoutePoint) -> f64 {
    let earth_radius = 6_371_000.0_f64;
    let lat1 = a.latitude.to_radians();
    let lat2 = b.latitude.to_radians();
    let dlat = (b.latitude - a.latitude).to_radians();
    let dlon = (b.longitude - a.longitude).to_radians();
    let haversine = (dlat * 0.5).sin().powi(2)
        + lat1.cos() * lat2.cos() * (dlon * 0.5).sin().powi(2);
    earth_radius * (2.0 * haversine.sqrt().asin())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(ts: u64, lat: f64, lon: f64) -> PliLocationUpdate {
        PliLocationUpdate {
            uid: "device".to_owned(),
            callsign: "Unit".to_owned(),
            lat,
            lon,
            ts,
            received_at: ts,
        }
    }

    #[test]
    fn records_in_timestamp_order_and_deduplicates() {
        let mut state = RouteState::default();
        state.record(&update(3, 59.0, 24.0));
        state.record(&update(1, 58.0, 23.0));
        state.record(&update(3, 59.0, 24.0));

        let points = state.get("device").expect("track should exist").points();
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].timestamp, 1);
        assert_eq!(points[1].timestamp, 3);
    }

    #[test]
    fn replaces_same_timestamp_when_position_changes() {
        let mut state = RouteState::default();
        state.record(&update(10, 59.0, 24.0));
        state.record(&update(10, 59.1, 24.1));

        let points = state.get("device").expect("track should exist").points();
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].latitude, 59.1);
    }

    #[test]
    fn rejects_invalid_coordinates() {
        let mut state = RouteState::default();
        state.record(&update(1, 91.0, 24.0));
        state.record(&update(2, 59.0, 181.0));
        assert!(state.get("device").is_none());
    }
}
