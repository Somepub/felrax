//! Route state and geometry for the map model.

mod geometry;
mod history;

use super::pli::PliLocationUpdate;
use crate::platform::location::LocationProviderKind;
#[cfg(not(target_arch = "wasm32"))]
use geometry::sanitize_track;
use geometry::{build_display_points, distance_meters, insert_raw_point};
pub use geometry::{route_points_connect, route_points_uncertain};
pub use history::RouteHistoryStore;
use parking_lot::RwLock;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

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
