#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_arch = "wasm32")]
pub mod wasm;

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpsOrigin {
    #[default]
    Device,
    Manual,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpsLocation {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy: f64,
    pub altitude: Option<f64>,
    pub speed: Option<f64>,
    pub heading_deg: Option<f64>,
    pub timestamp: u64,
    pub origin: GpsOrigin,
}

pub const MIN_LATITUDE_DEGREES: f64 = -90.0;
pub const MAX_LATITUDE_DEGREES: f64 = 90.0;
pub const MIN_LONGITUDE_DEGREES: f64 = -180.0;
pub const MAX_LONGITUDE_DEGREES: f64 = 180.0;
pub const MIN_ALTITUDE_METERS: f64 = -12_000.0;
pub const MAX_ALTITUDE_METERS: f64 = 100_000.0;
pub const MIN_SPEED_METERS_PER_SECOND: f64 = 0.0;
pub const MAX_SPEED_METERS_PER_SECOND: f64 = 1_200.0;
pub const MAX_ACCURACY_METERS: f64 = 100_000.0;

pub fn within(value: f64, min: f64, max: f64) -> bool {
    value.is_finite() && value >= min && value <= max
}

impl GpsLocation {
    pub fn sanitized(mut self) -> Option<Self> {
        if !within(self.latitude, MIN_LATITUDE_DEGREES, MAX_LATITUDE_DEGREES)
            || !within(self.longitude, MIN_LONGITUDE_DEGREES, MAX_LONGITUDE_DEGREES)
        {
            log::warn!(
                "discarding GPS fix outside valid coordinate range latitude={} longitude={}",
                self.latitude,
                self.longitude
            );
            return None;
        }

        self.accuracy = if within(self.accuracy, 0.0, MAX_ACCURACY_METERS) {
            self.accuracy
        } else if self.accuracy.is_finite() && self.accuracy > MAX_ACCURACY_METERS {
            MAX_ACCURACY_METERS
        } else {
            0.0
        };

        self.altitude = discard_outside(
            self.altitude,
            MIN_ALTITUDE_METERS,
            MAX_ALTITUDE_METERS,
            "altitude",
        );
        self.speed = discard_outside(
            self.speed,
            MIN_SPEED_METERS_PER_SECOND,
            MAX_SPEED_METERS_PER_SECOND,
            "speed",
        );
        self.heading_deg = self
            .heading_deg
            .filter(|value| value.is_finite())
            .map(|value| value.rem_euclid(360.0));

        Some(self)
    }
}

fn discard_outside(value: Option<f64>, min: f64, max: f64, field: &str) -> Option<f64> {
    match value {
        Some(value) if within(value, min, max) => Some(value),
        Some(value) => {
            log::trace!("discarding GPS {field}={value} outside [{min}, {max}]");
            None
        }
        None => None,
    }
}

pub type GpsStateHandle = Arc<RwLock<Option<GpsLocation>>>;

#[derive(Debug, Clone)]
pub struct GpsSettings {
    pub enabled: bool,
    pub interval_ms: u64,
}

impl Default for GpsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_ms: 1000,
        }
    }
}

#[cfg(target_os = "android")]
pub use android::AndroidGpsManager as GpsManager;

#[cfg(target_os = "linux")]
pub use linux::LinuxGpsManager as GpsManager;

#[cfg(target_os = "windows")]
pub use windows::WindowsGpsManager as GpsManager;

#[cfg(target_arch = "wasm32")]
pub use wasm::WasmGpsManager as GpsManager;

#[cfg(test)]
mod tests {
    use super::*;

    fn fix() -> GpsLocation {
        GpsLocation {
            latitude: 59.437,
            longitude: 24.7536,
            accuracy: 5.0,
            altitude: Some(41.6),
            speed: Some(3.25),
            heading_deg: Some(90.0),
            timestamp: 1,
            origin: GpsOrigin::Device,
        }
    }

    #[test]
    fn discards_sentinel_altitude_and_speed() {
        let sanitized = GpsLocation {
            altitude: Some(f64::MAX),
            speed: Some(f64::MAX),
            heading_deg: Some(f64::NAN),
            ..fix()
        }
        .sanitized()
        .expect("position is valid");

        assert_eq!(sanitized.altitude, None);
        assert_eq!(sanitized.speed, None);
        assert_eq!(sanitized.heading_deg, None);
    }

    #[test]
    fn discards_out_of_range_altitude_and_negative_speed() {
        let sanitized = GpsLocation {
            altitude: Some(MAX_ALTITUDE_METERS + 1.0),
            speed: Some(-1.0),
            ..fix()
        }
        .sanitized()
        .expect("position is valid");

        assert_eq!(sanitized.altitude, None);
        assert_eq!(sanitized.speed, None);
    }

    #[test]
    fn keeps_plausible_values() {
        let sanitized = fix().sanitized().expect("position is valid");

        assert_eq!(sanitized.altitude, Some(41.6));
        assert_eq!(sanitized.speed, Some(3.25));
        assert_eq!(sanitized.heading_deg, Some(90.0));
        assert_eq!(sanitized.accuracy, 5.0);
    }

    #[test]
    fn normalizes_heading_and_clamps_accuracy() {
        let sanitized = GpsLocation {
            heading_deg: Some(-90.0),
            accuracy: MAX_ACCURACY_METERS * 2.0,
            ..fix()
        }
        .sanitized()
        .expect("position is valid");

        assert_eq!(sanitized.heading_deg, Some(270.0));
        assert_eq!(sanitized.accuracy, MAX_ACCURACY_METERS);
        assert_eq!(
            GpsLocation {
                accuracy: f64::INFINITY,
                ..fix()
            }
            .sanitized()
            .expect("position is valid")
            .accuracy,
            0.0
        );
    }

    #[test]
    fn rejects_unusable_positions() {
        for (latitude, longitude) in [
            (f64::MAX, 24.7536),
            (f64::NAN, 24.7536),
            (59.437, f64::INFINITY),
            (91.0, 24.7536),
            (59.437, -181.0),
        ] {
            assert!(
                GpsLocation {
                    latitude,
                    longitude,
                    ..fix()
                }
                .sanitized()
                .is_none()
            );
        }
    }
}
