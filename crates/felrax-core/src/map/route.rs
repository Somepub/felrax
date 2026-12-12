//! Route state and geometry for the map model.

use super::pli::PliLocationUpdate;
use crate::platform::location::LocationProviderKind;
use parking_lot::RwLock;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Condvar, Mutex as StdMutex};

#[cfg(not(target_arch = "wasm32"))]
use crate::platform::secure_storage;

#[cfg(not(target_arch = "wasm32"))]
use zeroize::Zeroizing;

const MAX_POINTS_PER_TRACK: usize = 10_000;
const MAX_RAW_POINTS_PER_TRACK: usize = 30_000;
const MAX_TRACKS: usize = 256;
const MAX_TOTAL_RAW_POINTS: usize = 400_000;
#[cfg(not(target_arch = "wasm32"))]
const ROUTE_FLUSH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);
const ROUTE_MIN_DISTANCE_METERS: f64 = 3.0;
const ROUTE_MIN_INTERVAL_SECONDS: u64 = 5;
const ROUTE_MAX_ACCURACY_METERS: f64 = 150.0;
const ROUTE_MAX_SPEED_MPS: f64 = 35.0;
const ROUTE_GAP_BREAK_SECONDS: u64 = 15 * 60;
const ROUTE_SPIKE_RETURN_RADIUS_METERS: f64 = 250.0;
const ROUTE_SPIKE_EXCURSION_METERS: f64 = 100.0;
const ROUTE_SPIKE_MAX_DURATION_SECONDS: u64 = 30 * 60;
const ROUTE_STATIONARY_RADIUS_METERS: f64 = 60.0;
const ROUTE_STATIONARY_WINDOW_SECONDS: u64 = 15 * 60;
const ROUTE_DETOUR_MAX_INTERIOR_POINTS: usize = 8;
const ROUTE_DETOUR_DIRECT_RADIUS_METERS: f64 = 180.0;
const ROUTE_DETOUR_MIN_PATH_METERS: f64 = 180.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutePointStatus {
    Normal,
    UncertainAccuracy,
    IsolatedJump,
    GapBoundary,
}

impl RoutePointStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal fix",
            Self::UncertainAccuracy => "Low accuracy",
            Self::IsolatedJump => "Possible outlier",
            Self::GapBoundary => "Segment boundary",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RoutePoint {
    pub latitude: f64,
    pub longitude: f64,
    pub timestamp: u64,
    pub received_at: u64,
    #[serde(default)]
    pub source: RoutePointSource,
    #[serde(default)]
    pub accuracy: Option<f64>,
    #[serde(default)]
    pub speed_mps: Option<f64>,
    #[serde(default)]
    pub provider: LocationProviderKind,
    #[serde(default)]
    pub elapsed_realtime_ns: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum RoutePointSource {
    Local,
    #[default]
    Live,
    History,
    Cache,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RouteTrack {
    pub uid: String,
    pub callsign: String,
    points: Vec<RoutePoint>,
    #[serde(default)]
    raw_points: Vec<RoutePoint>,
}

impl RouteTrack {
    pub fn points(&self) -> &[RoutePoint] {
        &self.points
    }

    pub fn raw_points(&self) -> &[RoutePoint] {
        &self.raw_points
    }

    pub fn point_status(&self, point: RoutePoint) -> RoutePointStatus {
        let Some(index) = self.points.iter().position(|candidate| {
            candidate.timestamp == point.timestamp
                && candidate.received_at == point.received_at
                && candidate.latitude == point.latitude
                && candidate.longitude == point.longitude
        }) else {
            return RoutePointStatus::Normal;
        };
        if point.accuracy.is_some_and(|accuracy| accuracy > 75.0) {
            return RoutePointStatus::UncertainAccuracy;
        }
        let previous = index
            .checked_sub(1)
            .and_then(|index| self.points.get(index));
        let next = self.points.get(index + 1);
        if previous.is_some_and(|previous| !route_points_connect(*previous, point))
            || next.is_some_and(|next| !route_points_connect(point, *next))
        {
            return RoutePointStatus::GapBoundary;
        }
        if previous.is_some_and(|previous| route_points_uncertain(*previous, point))
            || next.is_some_and(|next| route_points_uncertain(point, *next))
        {
            return RoutePointStatus::UncertainAccuracy;
        }
        if let (Some(previous), Some(next)) = (previous, next) {
            let direct = distance_meters(*previous, *next);
            let detour = distance_meters(*previous, point) + distance_meters(point, *next);
            if direct <= 300.0 && detour > direct.max(1.0) * 2.0 {
                return RoutePointStatus::IsolatedJump;
            }
        }
        RoutePointStatus::Normal
    }

    pub fn observation_count(&self) -> usize {
        self.raw_points.len()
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
            .filter(|pair| route_points_connect(pair[0], pair[1]))
            .map(|pair| distance_meters(pair[0], pair[1]))
            .sum()
    }

    pub fn filtered_since(&self, cutoff: Option<u64>) -> Option<Self> {
        let Some(cutoff) = cutoff else {
            return Some(self.clone());
        };
        let first = self
            .points
            .iter()
            .position(|point| point.timestamp >= cutoff)?;
        Some(Self {
            uid: self.uid.clone(),
            callsign: self.callsign.clone(),
            points: self.points[first..].to_vec(),
            raw_points: self.raw_points[first_raw_index(&self.raw_points, cutoff)..].to_vec(),
        })
    }

    pub fn limited_to_latest_points(mut self, max_points: usize) -> Self {
        if self.points.len() <= max_points {
            return self;
        }
        let point_start = self.points.len().saturating_sub(max_points);
        let cutoff = self.points[point_start].timestamp;
        self.points.drain(..point_start);
        let raw_start = first_raw_index(&self.raw_points, cutoff);
        self.raw_points.drain(..raw_start);
        self
    }
}

fn first_raw_index(points: &[RoutePoint], cutoff: u64) -> usize {
    points.partition_point(|point| point.timestamp < cutoff)
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct RouteState {
    tracks: HashMap<String, RouteTrack>,
}

pub type RouteStateHandle = Arc<RwLock<RouteState>>;

#[cfg(not(target_arch = "wasm32"))]
const ROUTE_HISTORY_SCHEMA_VERSION: u32 = 1;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct PersistedRouteHistory {
    schema_version: u32,
    state: RouteState,
}

#[cfg_attr(target_arch = "wasm32", derive(Default))]
pub struct RouteHistoryStore {
    #[cfg(not(target_arch = "wasm32"))]
    path: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Arc<(StdMutex<bool>, Condvar)>,
    #[cfg(not(target_arch = "wasm32"))]
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<std::thread::JoinHandle<()>>,
    #[cfg(not(target_arch = "wasm32"))]
    restore_rx: Option<crossbeam_channel::Receiver<Option<RouteState>>>,
    #[cfg(not(target_arch = "wasm32"))]
    restore_ready: Arc<std::sync::atomic::AtomicBool>,
}

impl RouteHistoryStore {
    pub fn open(data_dir: Option<PathBuf>, persistent: bool, state: RouteStateHandle) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = persistent
                .then_some(data_dir)
                .flatten()
                .map(|dir| dir.join("pli-routes.encfx"));
            let pending = Arc::new((StdMutex::new(false), Condvar::new()));
            let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let restore_ready = Arc::new(std::sync::atomic::AtomicBool::new(path.is_none()));
            let (restore_tx, restore_rx) = crossbeam_channel::bounded(1);
            let restore_worker = path.as_ref().and_then(|path| {
                let path = path.clone();
                std::thread::Builder::new()
                    .name("felrax-route-restore".to_owned())
                    .spawn(move || {
                        let _ = restore_tx.send(load_route_state_for_restore(&path));
                    })
                    .ok()
            });
            let restore_rx = if restore_worker.is_some() {
                Some(restore_rx)
            } else {
                restore_ready.store(true, std::sync::atomic::Ordering::Release);
                None
            };
            let worker = path.as_ref().and_then(|path| {
                let pending = Arc::clone(&pending);
                let shutdown = Arc::clone(&shutdown);
                let restore_ready = Arc::clone(&restore_ready);
                let state = Arc::clone(&state);
                let path = path.clone();
                std::thread::Builder::new()
                    .name("felrax-route-persistence".to_owned())
                    .spawn(move || route_writer_loop(path, state, pending, shutdown, restore_ready))
                    .ok()
            });
            Self {
                path,
                pending,
                shutdown,
                worker,
                restore_rx,
                restore_ready,
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            let _ = (data_dir, persistent, state);
            Self {}
        }
    }

    pub fn poll_restore(&self, state: &mut RouteState) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = state;
            false
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(receiver) = self.restore_rx.as_ref() else {
                return false;
            };
            let restored = match receiver.try_recv() {
                Ok(restored) => restored,
                Err(crossbeam_channel::TryRecvError::Empty) => return false,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.restore_ready
                        .store(true, std::sync::atomic::Ordering::Release);
                    return false;
                }
            };
            let Some(restored) = restored else {
                self.restore_ready
                    .store(true, std::sync::atomic::Ordering::Release);
                return false;
            };
            state.merge_restored(restored);
            self.restore_ready
                .store(true, std::sync::atomic::Ordering::Release);
            log::debug!(
                "Restored route history tracks={} points={}",
                state.tracks.len(),
                state
                    .tracks
                    .values()
                    .map(|track| track.points.len())
                    .sum::<usize>()
            );
            true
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
        self.shutdown
            .store(true, std::sync::atomic::Ordering::Release);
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
fn load_route_state_for_restore(path: &std::path::Path) -> Option<RouteState> {
    let started = std::time::Instant::now();
    let persisted = match load_route_history(path) {
        Ok(persisted) if persisted.schema_version == ROUTE_HISTORY_SCHEMA_VERSION => persisted,
        Ok(persisted) => {
            log::warn!(
                "Ignoring route history schema={} expected={ROUTE_HISTORY_SCHEMA_VERSION}",
                persisted.schema_version
            );
            return None;
        }
        Err(error) => {
            let backup = path.with_extension("encfx.bak");
            match load_route_history(&backup) {
                Ok(persisted) if persisted.schema_version == ROUTE_HISTORY_SCHEMA_VERSION => {
                    log::warn!("Recovered route history from {}", backup.display());
                    persisted
                }
                Ok(persisted) => {
                    log::warn!(
                        "Ignoring route history backup schema={} expected={ROUTE_HISTORY_SCHEMA_VERSION}",
                        persisted.schema_version
                    );
                    return None;
                }
                Err(backup_error)
                    if !error.contains("not found") || !backup_error.contains("not found") =>
                {
                    log::warn!(
                        "Unable to restore route history (primary: {}; backup: {})",
                        error,
                        backup_error
                    );
                    return None;
                }
                Err(_) => return None,
            }
        }
    };
    let mut state = persisted.state;
    state.normalize();
    log::debug!(
        "Route history loaded in {}ms",
        started.elapsed().as_millis()
    );
    Some(state)
}

#[cfg(not(target_arch = "wasm32"))]
fn route_writer_loop(
    path: PathBuf,
    state: RouteStateHandle,
    pending: Arc<(StdMutex<bool>, Condvar)>,
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    restore_ready: Arc<std::sync::atomic::AtomicBool>,
) {
    loop {
        let dirty = {
            let (lock, wake) = &*pending;
            let mut dirty = match lock.lock() {
                Ok(value) => value,
                Err(_) => return,
            };
            while !*dirty && !shutdown.load(std::sync::atomic::Ordering::Acquire) {
                dirty = match wake.wait(dirty) {
                    Ok(value) => value,
                    Err(_) => return,
                };
            }
            if !*dirty && shutdown.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            *dirty = false;
            true
        };
        if !dirty {
            continue;
        }
        std::thread::sleep(ROUTE_FLUSH_INTERVAL);
        while !restore_ready.load(std::sync::atomic::Ordering::Acquire)
            && !shutdown.load(std::sync::atomic::Ordering::Acquire)
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if shutdown.load(std::sync::atomic::Ordering::Acquire) {
            break;
        }
        let snapshot = {
            let (lock, _) = &*pending;
            if let Ok(mut dirty) = lock.lock()
                && *dirty
            {
                *dirty = false;
            }
            PersistedRouteHistory {
                schema_version: ROUTE_HISTORY_SCHEMA_VERSION,
                state: state.read().clone(),
            }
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
fn write_route_history(
    path: &std::path::Path,
    snapshot: &PersistedRouteHistory,
) -> Result<(), String> {
    let json = serde_json::to_vec(snapshot).map_err(|error| format!("serialize: {error}"))?;
    let protected = secure_storage::protect(&json).map_err(|error| format!("encrypt: {error}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("create directory: {error}"))?;
    }
    let temporary = path.with_extension("encfx.tmp");
    let backup = path.with_extension("encfx.bak");
    std::fs::write(&temporary, protected).map_err(|error| format!("write temp: {error}"))?;
    if path.exists() {
        let _ = std::fs::remove_file(&backup);
        std::fs::rename(path, &backup).map_err(|error| format!("backup old file: {error}"))?;
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        if backup.exists() {
            let _ = std::fs::rename(&backup, path);
        }
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("install snapshot: {error}"));
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for RouteHistoryStore {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                path: None,
                pending: Arc::new((StdMutex::new(false), Condvar::new())),
                shutdown: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                worker: None,
                restore_rx: None,
                restore_ready: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {}
        }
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

    #[cfg(not(target_arch = "wasm32"))]
    fn merge_restored(&mut self, restored: Self) {
        if self.tracks.is_empty() {
            *self = restored;
            return;
        }

        let current = std::mem::take(self);
        *self = restored;
        for (uid, current_track) in current.tracks {
            let Some(restored_track) = self.tracks.get_mut(&uid) else {
                self.tracks.insert(uid, current_track);
                continue;
            };
            if !current_track.callsign.trim().is_empty() {
                restored_track.callsign = current_track.callsign;
            }
            let current_points = if current_track.raw_points.is_empty() {
                current_track.points
            } else {
                current_track.raw_points
            };
            for point in current_points {
                insert_raw_point(restored_track, point);
            }
            restored_track.points = build_display_points(&restored_track.raw_points);
        }
        self.enforce_limits();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn normalize(&mut self) {
        for track in self.tracks.values_mut() {
            sanitize_track(track);
        }
        self.enforce_limits();
    }

    fn enforce_limits(&mut self) {
        for track in self.tracks.values_mut() {
            if track.points.len() > MAX_POINTS_PER_TRACK {
                let excess = track.points.len() - MAX_POINTS_PER_TRACK;
                track.points.drain(..excess);
            }
            if track.raw_points.len() > MAX_RAW_POINTS_PER_TRACK {
                let excess = track.raw_points.len() - MAX_RAW_POINTS_PER_TRACK;
                track.raw_points.drain(..excess);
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
            .map(|track| track.raw_points.len())
            .sum::<usize>();
        if total_points <= MAX_TOTAL_RAW_POINTS {
            return;
        }
        let mut excess = total_points - MAX_TOTAL_RAW_POINTS;
        while excess > 0 {
            let Some(oldest_uid) = self
                .tracks
                .iter()
                .filter(|(_, track)| !track.raw_points.is_empty())
                .min_by_key(|(_, track)| {
                    track.raw_points.first().map_or(0, |point| point.timestamp)
                })
                .map(|(uid, _)| uid.clone())
            else {
                break;
            };
            let Some(track) = self.tracks.get_mut(&oldest_uid) else {
                break;
            };
            let remove = excess.min(track.raw_points.len());
            track.raw_points.drain(..remove);
            track.points = build_display_points(&track.raw_points);
            excess -= remove;
        }
        self.tracks.retain(|_, track| !track.raw_points.is_empty());
    }

    pub fn record_with_source(&mut self, update: &PliLocationUpdate, source: RoutePointSource) {
        if self.record_internal(update, source) {
            self.enforce_limits();
            if let Some(track) = self.tracks.get_mut(&update.uid) {
                track.points = build_display_points(&track.raw_points);
            }
        }
    }

    pub fn record_many_with_source(
        &mut self,
        updates: &[PliLocationUpdate],
        source: RoutePointSource,
    ) {
        let mut touched = HashSet::new();
        for update in updates {
            if self.record_internal(update, source) {
                touched.insert(update.uid.clone());
            }
        }
        self.enforce_limits();
        for uid in touched {
            if let Some(track) = self.tracks.get_mut(&uid) {
                track.points = build_display_points(&track.raw_points);
            }
        }
    }

    pub fn record(&mut self, update: &PliLocationUpdate) {
        self.record_with_source(update, RoutePointSource::Live);
    }

    fn record_internal(&mut self, update: &PliLocationUpdate, source: RoutePointSource) -> bool {
        if !update.lat.is_finite()
            || !update.lon.is_finite()
            || !(-90.0..=90.0).contains(&update.lat)
            || !(-180.0..=180.0).contains(&update.lon)
        {
            return false;
        }

        let accuracy = update
            .accuracy
            .and_then(|value| (value.is_finite() && value > 0.0 && value < 900.0).then_some(value));

        let track = self
            .tracks
            .entry(update.uid.clone())
            .or_insert_with(|| RouteTrack {
                uid: update.uid.clone(),
                callsign: update.callsign.clone(),
                points: Vec::new(),
                raw_points: Vec::new(),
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
            accuracy,
            speed_mps: update.speed_mps,
            provider: update
                .provider
                .as_deref()
                .map(LocationProviderKind::from_label)
                .unwrap_or_default(),
            elapsed_realtime_ns: update.elapsed_realtime_ns,
        };
        insert_raw_point(track, point);
        if track.raw_points.len() > MAX_RAW_POINTS_PER_TRACK {
            let excess = track.raw_points.len() - MAX_RAW_POINTS_PER_TRACK;
            track.raw_points.drain(..excess);
        }
        if self.tracks.len() > MAX_TRACKS
            && let Some(oldest_uid) = self
                .tracks
                .iter()
                .filter(|(uid, _)| *uid != &update.uid)
                .min_by_key(|(_, track)| track.end_time().unwrap_or_default())
                .map(|(uid, _)| uid.clone())
        {
            self.tracks.remove(&oldest_uid);
        }
        true
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn sanitize_track(track: &mut RouteTrack) {
    if track.raw_points.is_empty() {
        track.raw_points = track.points.clone();
    }
    track
        .raw_points
        .sort_by_key(|point| (point.timestamp, point.received_at));
    track.points = build_display_points(&track.raw_points);
}

fn insert_raw_point(track: &mut RouteTrack, point: RoutePoint) {
    let insertion = track
        .raw_points
        .binary_search_by_key(&point.timestamp, |existing| existing.timestamp)
        .unwrap_or_else(|index| index);
    let mut first = insertion;
    while first > 0
        && track
            .raw_points
            .get(first - 1)
            .is_some_and(|existing| existing.timestamp == point.timestamp)
    {
        first -= 1;
    }
    let mut end = first;
    while track
        .raw_points
        .get(end)
        .is_some_and(|existing| existing.timestamp == point.timestamp)
    {
        if let Some(existing) = track.raw_points.get_mut(end)
            && existing.latitude == point.latitude
            && existing.longitude == point.longitude
        {
            if point_quality(point) < point_quality(*existing) {
                *existing = point;
            }
            return;
        }
        end += 1;
    }
    track.raw_points.insert(end, point);
}

fn build_display_points(raw_points: &[RoutePoint]) -> Vec<RoutePoint> {
    let candidates = deduplicate_observations(raw_points)
        .into_iter()
        .filter(|point| {
            point
                .accuracy
                .is_none_or(|accuracy| accuracy <= ROUTE_MAX_ACCURACY_METERS)
        })
        .collect::<Vec<_>>();
    if candidates.len() == 2 {
        let first = candidates[0];
        let second = candidates[1];
        if should_suppress_stationary(first, second) || !route_points_plausible(first, second) {
            return vec![first];
        }
        return candidates;
    }
    if candidates.len() < 2 {
        return candidates;
    }

    let mut points = Vec::with_capacity(candidates.len());
    for (index, point) in candidates.iter().copied().enumerate() {
        if index > 0 && index + 1 < candidates.len() {
            let previous = candidates[index - 1];
            let next = candidates[index + 1];
            let bypasses = route_points_plausible(previous, next);
            let incoming = route_points_plausible(previous, point);
            let outgoing = route_points_plausible(point, next);
            if bypasses && (!incoming || !outgoing) {
                continue;
            }
        }
        if points
            .last()
            .is_some_and(|previous| should_suppress_stationary(*previous, point))
        {
            continue;
        }
        points.push(point);
    }

    remove_short_return_excursions(&mut points);
    remove_short_detours(&mut points);
    collapse_stationary_clusters(&mut points);
    points
}

fn deduplicate_observations(points: &[RoutePoint]) -> Vec<RoutePoint> {
    let mut result: Vec<RoutePoint> = Vec::with_capacity(points.len());
    for point in points.iter().copied() {
        if let Some(existing) = result.last_mut()
            && existing.timestamp == point.timestamp
        {
            if point_quality(point) < point_quality(*existing)
                || (point_quality(point) == point_quality(*existing)
                    && point.received_at >= existing.received_at)
            {
                *existing = point;
            }
            continue;
        }
        result.push(point);
    }
    result
}

fn remove_short_return_excursions(points: &mut Vec<RoutePoint>) {
    loop {
        let mut removed = false;
        let mut index = 1;
        while index + 1 < points.len() {
            let before = points[index - 1];
            let middle = points[index];
            let after = points[index + 1];
            let direct = distance_meters(before, after);
            let to_middle = distance_meters(before, middle);
            let from_middle = distance_meters(middle, after);
            let duration = after.timestamp.saturating_sub(before.timestamp);
            let low_confidence = middle.accuracy.is_none_or(|accuracy| accuracy >= 40.0)
                && middle.speed_mps.is_none_or(|speed| speed >= 12.0);
            if duration <= ROUTE_SPIKE_MAX_DURATION_SECONDS
                && direct <= ROUTE_SPIKE_RETURN_RADIUS_METERS
                && to_middle >= ROUTE_SPIKE_EXCURSION_METERS
                && from_middle >= ROUTE_SPIKE_EXCURSION_METERS
                && to_middle + from_middle > direct.max(1.0) * 2.5
                && low_confidence
            {
                points.remove(index);
                removed = true;
                continue;
            }
            index += 1;
        }
        if !removed {
            break;
        }
    }
}

fn remove_short_detours(points: &mut Vec<RoutePoint>) {
    let mut start = 0;
    while start + 2 < points.len() {
        let max_end =
            (start + ROUTE_DETOUR_MAX_INTERIOR_POINTS + 1).min(points.len().saturating_sub(1));
        let mut removed = false;
        for end in (start + 2)..=max_end {
            let before = points[start];
            let after = points[end];
            let direct = distance_meters(before, after);
            let duration = after.timestamp.saturating_sub(before.timestamp);
            if direct > ROUTE_DETOUR_DIRECT_RADIUS_METERS
                || duration > ROUTE_SPIKE_MAX_DURATION_SECONDS
            {
                continue;
            }
            let path = points[start..=end]
                .windows(2)
                .map(|pair| distance_meters(pair[0], pair[1]))
                .sum::<f64>();
            if path < ROUTE_DETOUR_MIN_PATH_METERS
                || path <= direct.max(1.0) * 2.5
                || !points[start + 1..end].iter().all(|point| {
                    point.accuracy.is_none_or(|accuracy| accuracy >= 40.0)
                        && point.speed_mps.is_none_or(|speed| speed >= 12.0)
                })
            {
                continue;
            }
            points.drain((start + 1)..end);
            removed = true;
            break;
        }
        if !removed {
            start += 1;
        }
    }
}

fn collapse_stationary_clusters(points: &mut Vec<RoutePoint>) {
    if points.len() < 3 {
        return;
    }
    let mut result = Vec::with_capacity(points.len());
    let mut cluster = Vec::new();
    for point in points.iter().copied() {
        let within_cluster = cluster.first().is_some_and(|first: &RoutePoint| {
            point.timestamp.saturating_sub(first.timestamp) <= ROUTE_STATIONARY_WINDOW_SECONDS
                && distance_meters(*first, point) <= ROUTE_STATIONARY_RADIUS_METERS
        });
        if within_cluster || cluster.is_empty() {
            cluster.push(point);
            continue;
        }
        flush_stationary_cluster(&mut result, &cluster);
        cluster.clear();
        cluster.push(point);
    }
    flush_stationary_cluster(&mut result, &cluster);
    *points = result;
}

fn flush_stationary_cluster(result: &mut Vec<RoutePoint>, cluster: &[RoutePoint]) {
    if cluster.len() < 3 {
        result.extend_from_slice(cluster);
        return;
    }
    let mut representative = cluster.to_vec();
    representative.sort_by(|left, right| {
        left.latitude
            .partial_cmp(&right.latitude)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let latitude = representative[representative.len() / 2].latitude;
    representative.sort_by(|left, right| {
        left.longitude
            .partial_cmp(&right.longitude)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let longitude = representative[representative.len() / 2].longitude;
    let mut first = cluster[0];
    first.latitude = latitude;
    first.longitude = longitude;
    let mut last = *cluster.last().unwrap_or(&first);
    last.latitude = latitude;
    last.longitude = longitude;
    result.push(first);
    if last.timestamp != first.timestamp {
        result.push(last);
    }
}

fn point_quality(point: RoutePoint) -> f64 {
    point.accuracy.unwrap_or(f64::INFINITY)
}

fn should_suppress_stationary(previous: RoutePoint, point: RoutePoint) -> bool {
    point.timestamp >= previous.timestamp
        && point.timestamp.saturating_sub(previous.timestamp) < ROUTE_MIN_INTERVAL_SECONDS
        && distance_meters(previous, point) < ROUTE_MIN_DISTANCE_METERS
}

fn max_speed_mps(left: RoutePoint, right: RoutePoint) -> f64 {
    let _ = (left, right);
    ROUTE_MAX_SPEED_MPS
}

pub fn route_points_connect(left: RoutePoint, right: RoutePoint) -> bool {
    let delta = right.timestamp.saturating_sub(left.timestamp);
    if delta == 0 || delta > ROUTE_GAP_BREAK_SECONDS {
        return false;
    }
    route_points_plausible(left, right)
}

pub fn route_points_uncertain(left: RoutePoint, right: RoutePoint) -> bool {
    let delta = right.timestamp.saturating_sub(left.timestamp);
    if delta == 0 {
        return false;
    }
    if left.accuracy.is_some_and(|accuracy| accuracy > 50.0)
        || right.accuracy.is_some_and(|accuracy| accuracy > 50.0)
    {
        return true;
    }
    let observed_speed = distance_meters(left, right) / delta as f64;
    left.accuracy.is_none()
        && right.accuracy.is_none()
        && observed_speed > 18.0
        && left.speed_mps.is_none()
        && right.speed_mps.is_none()
}

fn route_points_plausible(left: RoutePoint, right: RoutePoint) -> bool {
    let delta = right.timestamp.saturating_sub(left.timestamp);
    if delta == 0 {
        return false;
    }
    let max_distance = max_speed_mps(left, right) * delta as f64 + ROUTE_MIN_DISTANCE_METERS;
    distance_meters(left, right) <= max_distance
}

fn distance_meters(a: RoutePoint, b: RoutePoint) -> f64 {
    let earth_radius = 6_371_000.0_f64;
    let lat1 = a.latitude.to_radians();
    let lat2 = b.latitude.to_radians();
    let dlat = (b.latitude - a.latitude).to_radians();
    let dlon = (b.longitude - a.longitude).to_radians();
    let haversine =
        (dlat * 0.5).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon * 0.5).sin().powi(2);
    earth_radius * (2.0 * haversine.sqrt().asin())
}

#[cfg(test)]
mod tests {
    use super::{PliLocationUpdate, RoutePointSource, RouteState};
    fn update(ts: u64, lat: f64, lon: f64) -> PliLocationUpdate {
        PliLocationUpdate {
            uid: "device".to_owned(),
            callsign: "Unit".to_owned(),
            lat,
            lon,
            ts,
            received_at: ts,
            accuracy: None,
            speed_mps: None,
            course_degrees: None,
            provider: None,
            elapsed_realtime_ns: None,
            symbol: None,
        }
    }

    #[test]
    fn records_in_timestamp_order_and_deduplicates() {
        let mut state = RouteState::default();
        state.record(&update(3, 59.0, 24.0));
        state.record(&update(1, 59.0001, 24.0001));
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
        let mut improved = update(10, 59.1, 24.1);
        improved.accuracy = Some(5.0);
        state.record(&improved);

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

    #[test]
    fn suppresses_stationary_local_samples() {
        let mut state = RouteState::default();
        state.record_with_source(&update(100, 59.0, 24.0), RoutePointSource::Local);
        state.record_with_source(&update(101, 59.0, 24.000001), RoutePointSource::Local);
        assert_eq!(
            state
                .get("device")
                .expect("track should exist")
                .points()
                .len(),
            1
        );

        state.record_with_source(&update(105, 59.0, 24.000001), RoutePointSource::Local);
        assert_eq!(
            state
                .get("device")
                .expect("track should exist")
                .points()
                .len(),
            2
        );
    }

    #[test]
    fn rejects_impossible_speed_points() {
        let mut state = RouteState::default();
        state.record(&update(100, 59.0, 24.0));
        state.record(&update(101, 59.01, 24.01));
        assert_eq!(
            state
                .get("device")
                .expect("track should exist")
                .points()
                .len(),
            1
        );
    }

    #[test]
    fn removes_return_spikes() {
        let mut state = RouteState::default();
        state.record(&update(100, 59.0, 24.0));
        state.record(&update(110, 59.002, 24.002));
        state.record(&update(120, 59.00001, 24.00001));
        let points = state.get("device").expect("track should exist").points();
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].timestamp, 100);
        assert_eq!(points[1].timestamp, 120);
    }

    #[test]
    fn removes_multi_point_detours() {
        let mut state = RouteState::default();
        state.record(&update(100, 59.0, 24.0));
        state.record(&update(110, 59.001, 24.001));
        state.record(&update(120, 59.002, 24.002));
        state.record(&update(130, 59.001, 24.001));
        state.record(&update(140, 59.00001, 24.00001));
        let points = state.get("device").expect("track should exist").points();
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].timestamp, 100);
        assert_eq!(points[1].timestamp, 140);
    }

    #[test]
    fn keeps_a_well_confident_short_return() {
        let mut state = RouteState::default();
        for (timestamp, latitude, longitude) in [
            (100, 59.0, 24.0),
            (110, 59.001, 24.001),
            (120, 59.002, 24.002),
            (130, 59.001, 24.001),
            (140, 59.00001, 24.00001),
        ] {
            let mut point = update(timestamp, latitude, longitude);
            point.accuracy = Some(5.0);
            state.record(&point);
        }
        assert!(
            state
                .get("device")
                .is_some_and(|track| track.points().len() > 2)
        );
    }
}
