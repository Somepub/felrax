use crate::{
    platform::location::{GpsLocation, GpsOrigin},
    profile::MapCamera,
};
use web_time::{Duration, Instant};

const INITIAL_WORLD_LATITUDE: f64 = 20.0;
const INITIAL_WORLD_LONGITUDE: f64 = 0.0;
const INITIAL_WORLD_ZOOM: f64 = 2.0;
const INITIAL_LOCATION_ZOOM: f64 = 8.0;
const INITIAL_LOCATION_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraStartupAction {
    Restore(MapCamera),
    Center(MapCamera),
    Retry(Duration),
    KeepCurrent,
}

pub struct MapCameraStartup {
    saved_camera: Option<MapCamera>,
    initial_location_started_at: Option<Instant>,
}

impl MapCameraStartup {
    pub fn new(saved_camera: Option<MapCamera>, now: Instant) -> Self {
        let saved_camera = saved_camera.filter(|camera| camera.is_valid());
        Self {
            saved_camera,
            initial_location_started_at: saved_camera.is_none().then_some(now),
        }
    }

    pub fn is_pending(&self) -> bool {
        self.saved_camera.is_some() || self.initial_location_started_at.is_some()
    }

    pub fn advance(
        &mut self,
        now: Instant,
        map_ready: bool,
        current_camera: Option<MapCamera>,
        location_enabled: bool,
        current_gps: Option<GpsLocation>,
        gps_is_cached: bool,
    ) -> CameraStartupAction {
        if !self.is_pending() {
            return CameraStartupAction::KeepCurrent;
        }
        if !map_ready {
            return CameraStartupAction::Retry(Duration::from_millis(250));
        }
        if let Some(camera) = self.saved_camera.take() {
            self.initial_location_started_at = None;
            return CameraStartupAction::Restore(camera);
        }

        let Some(started_at) = self.initial_location_started_at else {
            return CameraStartupAction::KeepCurrent;
        };
        let Some(camera) = current_camera else {
            return CameraStartupAction::Retry(Duration::from_millis(250));
        };
        let still_at_world_view = (camera.latitude - INITIAL_WORLD_LATITUDE).abs() < 0.00001
            && (camera.longitude - INITIAL_WORLD_LONGITUDE).abs() < 0.00001
            && (camera.zoom - INITIAL_WORLD_ZOOM).abs() < 0.001;
        if !still_at_world_view || !location_enabled {
            self.initial_location_started_at = None;
            return CameraStartupAction::KeepCurrent;
        }

        if !gps_is_cached
            && let Some(location) = current_gps.filter(|location| {
                location.origin == GpsOrigin::Device
                    && MapCamera {
                        latitude: location.latitude,
                        longitude: location.longitude,
                        zoom: INITIAL_LOCATION_ZOOM,
                    }
                    .is_valid()
            })
        {
            self.initial_location_started_at = None;
            return CameraStartupAction::Center(MapCamera {
                latitude: location.latitude,
                longitude: location.longitude,
                zoom: INITIAL_LOCATION_ZOOM,
            });
        }

        if now.duration_since(started_at) >= INITIAL_LOCATION_WAIT {
            self.initial_location_started_at = None;
            CameraStartupAction::KeepCurrent
        } else {
            CameraStartupAction::Retry(Duration::from_millis(250))
        }
    }
}
