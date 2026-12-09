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
