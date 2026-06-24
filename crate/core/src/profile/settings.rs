use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum ScreenOrientation {
    #[default]
    Auto,
    Landscape,
    Portrait,
}

impl ScreenOrientation {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Landscape => "Landscape",
            Self::Portrait => "Portrait",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum LocationSource {
    #[default]
    Auto,
    GpsOnly,
    NetworkOnly,
}

impl LocationSource {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::GpsOnly => "GPS",
            Self::NetworkOnly => "Network",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum ReportingRate {
    #[default]
    Default,
    Fast,
    BatterySaver,
    Manual,
}

impl ReportingRate {
    pub const ALL: &'static [ReportingRate] = &[
        ReportingRate::Default,
        ReportingRate::Fast,
        ReportingRate::BatterySaver,
        ReportingRate::Manual,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::Default => "Default (1 min)",
            Self::Fast => "Fast (30 s)",
            Self::BatterySaver => "Battery Saver (2 min)",
            Self::Manual => "Manual",
        }
    }

    pub fn interval_seconds(&self, manual: u32) -> u32 {
        match self {
            Self::Default => 60,
            Self::Fast => 30,
            Self::BatterySaver => 120,
            Self::Manual => manual,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_location_enabled")]
    pub location_enabled: bool,

    #[serde(default)]
    pub location_source: LocationSource,

    #[serde(default)]
    pub reporting_rate: ReportingRate,

    #[serde(default = "default_manual_interval")]
    pub manual_interval_seconds: u32,

    #[cfg(target_os = "android")]
    #[serde(default)]
    pub screen_orientation: ScreenOrientation,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            location_enabled: true,
            location_source: LocationSource::Auto,
            reporting_rate: ReportingRate::Default,
            manual_interval_seconds: 30,
            #[cfg(target_os = "android")]
            screen_orientation: ScreenOrientation::Auto,
        }
    }
}

fn default_manual_interval() -> u32 {
    30
}

fn default_location_enabled() -> bool {
    true
}
