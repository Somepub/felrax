use super::ProviderPreference;
use crate::profile::{LocationMode, LocationPowerMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocationSettings {
    pub enabled: bool,
    pub interval_ms: u64,
    pub preference: ProviderPreference,
    pub power_mode: LocationPowerMode,
}

impl LocationSettings {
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

impl Default for LocationSettings {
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
