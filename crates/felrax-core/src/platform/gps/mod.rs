//! GPS sources and location provider coordination.

#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "windows")]
mod windows;

#[cfg(any(target_os = "linux", target_os = "windows"))]
mod network;

#[cfg(any(target_os = "linux", target_os = "windows"))]
mod serial;

#[cfg(not(target_arch = "wasm32"))]
mod nmea;

#[cfg(not(target_arch = "wasm32"))]
mod radio;

#[cfg(target_arch = "wasm32")]
pub mod wasm;

mod cache;
mod coordinator;

pub use cache::LastKnownLocationStore;
pub use coordinator::{LocationCoordinator, ProviderAction, ProviderChannel, ProviderPreference};

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) use network::fetch_location_api;

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub use serial::available_serial_ports;

use crate::profile::{LocationMode, LocationPowerMode, NativeLocationPlatform, Settings};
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LocationProviderKind {
    #[default]
    Unknown,
    AndroidGps,
    AndroidNetwork,
    WindowsLocation,
    LinuxGpsd,
    LinuxLocationApi,
    NetworkLocation,
    SerialGps,
    Nmea,
    Browser,
    External,
}

impl LocationProviderKind {
    pub fn from_label(label: &str) -> Self {
        match label.trim() {
            "Android GNSS" => Self::AndroidGps,
            "Android Network" => Self::AndroidNetwork,
            "Windows location" => Self::WindowsLocation,
            "Linux GPSD" => Self::LinuxGpsd,
            "Linux location API" => Self::LinuxLocationApi,
            "Network location" => Self::NetworkLocation,
            "Serial GPS" => Self::SerialGps,
            "NMEA UDP" => Self::Nmea,
            "WebView network" => Self::Browser,
            "External" => Self::External,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::AndroidGps => "Android GNSS",
            Self::AndroidNetwork => "Android Network",
            Self::WindowsLocation => "Windows location",
            Self::LinuxGpsd => "Linux GPSD",
            Self::LinuxLocationApi => "Linux location API",
            Self::NetworkLocation => "Network location",
            Self::SerialGps => "Serial GPS",
            Self::Nmea => "NMEA UDP",
            Self::Browser => "WebView network",
            Self::External => "External",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LocationFixState {
    #[default]
    Disabled,
    Unavailable,
    Searching,
    Fix,
}

impl LocationFixState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => "Disabled",
            Self::Unavailable => "Unavailable",
            Self::Searching => "Searching",
            Self::Fix => "Fix",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocationStatus {
    pub provider: LocationProviderKind,
    pub state: LocationFixState,
    pub provider_enabled: bool,
    #[serde(default)]
    pub error: Option<String>,
    pub satellites_visible: u16,
    pub satellites_used: u16,
    pub updated_at: u64,
}

impl LocationStatus {
    pub fn now(
        provider: LocationProviderKind,
        state: LocationFixState,
        provider_enabled: bool,
    ) -> Self {
        Self {
            provider,
            state,
            provider_enabled,
            error: None,
            updated_at: web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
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
    #[serde(default)]
    pub provider: LocationProviderKind,
    #[serde(default)]
    pub elapsed_realtime_ns: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocationReportState {
    pub last_fix_at: Option<u64>,
    pub last_pli_queued_at: Option<u64>,
    pub last_pli_sent_at: Option<u64>,
    pub last_pli_failed_at: Option<u64>,
    pub last_pli_skip_reason: Option<String>,
    pub last_pli_error: Option<String>,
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
pub type LocationStatusHandle = Arc<RwLock<LocationStatus>>;
pub type LocationReportStateHandle = Arc<RwLock<LocationReportState>>;

pub fn searching_status(mode: LocationMode) -> LocationStatus {
    searching_status_for(mode, NativeLocationPlatform::default())
}

pub fn searching_status_for(
    mode: LocationMode,
    native_platform: NativeLocationPlatform,
) -> LocationStatus {
    #[cfg(not(target_arch = "wasm32"))]
    let _ = native_platform;
    let provider = match mode {
        LocationMode::WebNetwork => LocationProviderKind::Browser,
        LocationMode::Manual => LocationProviderKind::Unknown,
        #[cfg(target_arch = "wasm32")]
        LocationMode::Auto
        | LocationMode::Native
        | LocationMode::Gnss
        | LocationMode::Serial
        | LocationMode::Radio
            if native_platform == NativeLocationPlatform::Android =>
        {
            LocationProviderKind::AndroidGps
        }
        #[cfg(target_arch = "wasm32")]
        LocationMode::Network if native_platform == NativeLocationPlatform::Android => {
            LocationProviderKind::AndroidNetwork
        }
        #[cfg(target_arch = "wasm32")]
        LocationMode::Auto
        | LocationMode::Native
        | LocationMode::Gnss
        | LocationMode::Serial
        | LocationMode::Radio
            if native_platform == NativeLocationPlatform::Windows =>
        {
            LocationProviderKind::WindowsLocation
        }
        #[cfg(target_arch = "wasm32")]
        LocationMode::Auto
        | LocationMode::Native
        | LocationMode::Gnss
        | LocationMode::Serial
        | LocationMode::Radio
        | LocationMode::Network
            if native_platform == NativeLocationPlatform::Linux =>
        {
            LocationProviderKind::LinuxGpsd
        }
        #[cfg(target_os = "android")]
        LocationMode::Auto
        | LocationMode::Native
        | LocationMode::Gnss
        | LocationMode::Serial
        | LocationMode::Radio => LocationProviderKind::AndroidGps,
        #[cfg(target_os = "android")]
        LocationMode::Network => LocationProviderKind::AndroidNetwork,
        #[cfg(target_os = "windows")]
        LocationMode::Auto | LocationMode::Native | LocationMode::Gnss => {
            LocationProviderKind::WindowsLocation
        }
        #[cfg(target_os = "windows")]
        LocationMode::Network => LocationProviderKind::NetworkLocation,
        #[cfg(target_os = "windows")]
        LocationMode::Serial => LocationProviderKind::SerialGps,
        #[cfg(target_os = "windows")]
        LocationMode::Radio => LocationProviderKind::Nmea,
        #[cfg(target_os = "linux")]
        LocationMode::Auto | LocationMode::Native | LocationMode::Gnss => {
            LocationProviderKind::LinuxGpsd
        }
        #[cfg(target_os = "linux")]
        LocationMode::Network => LocationProviderKind::NetworkLocation,
        #[cfg(target_os = "linux")]
        LocationMode::Serial => LocationProviderKind::SerialGps,
        #[cfg(target_os = "linux")]
        LocationMode::Radio => LocationProviderKind::Nmea,
        #[cfg(not(any(target_os = "android", target_os = "windows", target_os = "linux")))]
        LocationMode::Auto
        | LocationMode::Native
        | LocationMode::Gnss
        | LocationMode::Serial
        | LocationMode::Radio
        | LocationMode::Network => LocationProviderKind::Unknown,
    };
    LocationStatus::now(
        provider,
        if mode == LocationMode::Manual {
            LocationFixState::Disabled
        } else {
            LocationFixState::Searching
        },
        mode != LocationMode::Manual,
    )
}

pub fn apply_profile_settings(manager: &GpsManager, settings: &Settings) -> Result<(), String> {
    manager.configure_endpoint(
        &settings.linux_gpsd_address,
        &settings.serial_gps_port,
        settings.serial_gps_baud_rate,
        settings.radio_gnss_port,
        &settings.linux_location_api_url,
    );
    let interval_ms = settings.location_interval_seconds() as i64 * 1000;
    let preference = ProviderPreference::from_location_mode(settings.location_mode);
    log::info!(
        "Applying location provider mode={} enabled={} interval={}ms power_mode={} native_available={}",
        settings.location_mode.label(),
        settings.location_enabled,
        interval_ms,
        settings.location_power_mode.label(),
        settings.native_location_available,
    );
    if !settings.location_enabled {
        manager.apply_settings(GpsSettings::new(
            false,
            interval_ms,
            preference,
            settings.location_power_mode,
        ));
        return manager.stop_location_updates();
    }
    if settings.location_mode == LocationMode::WebNetwork {
        #[cfg(not(target_arch = "wasm32"))]
        manager.stop_location_updates()?;
        #[cfg(target_arch = "wasm32")]
        {
            manager.apply_settings(GpsSettings::new(
                true,
                interval_ms,
                preference,
                settings.location_power_mode,
            ));
            manager.start_location_updates()?;
        }
    } else if settings.location_mode == LocationMode::Manual {
        manager.stop_location_updates()?;
    } else {
        #[cfg(target_arch = "wasm32")]
        manager.stop_location_updates()?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            manager.apply_settings(GpsSettings::new(
                true,
                interval_ms,
                preference,
                settings.location_power_mode,
            ));
            manager.start_location_updates()?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpsSettings {
    pub enabled: bool,
    pub interval_ms: u64,
    pub preference: ProviderPreference,
    pub power_mode: LocationPowerMode,
}

impl GpsSettings {
    pub fn new(
        enabled: bool,
        interval_ms: i64,
        preference: ProviderPreference,
        power_mode: LocationPowerMode,
    ) -> Self {
        Self {
            enabled,
            interval_ms: interval_ms.max(100) as u64,
            preference,
            power_mode,
        }
    }
}

impl Default for GpsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_ms: 1000,
            preference: ProviderPreference::Auto,
            power_mode: LocationPowerMode::Adaptive,
        }
    }
}

impl ProviderPreference {
    pub fn from_location_mode(mode: LocationMode) -> Self {
        match mode {
            #[cfg(target_os = "android")]
            LocationMode::Gnss => Self::Auto,
            #[cfg(not(target_os = "android"))]
            LocationMode::Gnss => Self::SatelliteOnly,
            LocationMode::Serial => Self::Serial,
            LocationMode::Radio => Self::Radio,
            LocationMode::Network => Self::NetworkOnly,
            LocationMode::Auto | LocationMode::Native => Self::Auto,
            LocationMode::WebNetwork | LocationMode::Manual => Self::Auto,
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
            provider: LocationProviderKind::AndroidGps,
            elapsed_realtime_ns: None,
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
