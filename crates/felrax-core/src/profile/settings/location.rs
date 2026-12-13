use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LocationMode {
    #[default]
    Auto,
    Native,
    Gnss,
    Serial,
    Radio,
    Network,
    WebNetwork,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NativeLocationPlatform {
    None,
    Android,
    Windows,
    Linux,
}

impl Default for NativeLocationPlatform {
    fn default() -> Self {
        super::native_location_platform()
    }
}

impl LocationMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Native if cfg!(target_os = "windows") => "Windows location",
            Self::Native => "System location",
            Self::Gnss if cfg!(target_os = "android") => "Android GNSS",
            Self::Network if cfg!(target_os = "android") => "Android Network",
            Self::Gnss if cfg!(target_os = "linux") => "Linux GPSD",
            Self::Serial => "Serial GPS",
            Self::Radio => "Radio GNSS",
            Self::Network if cfg!(target_os = "linux") => "Linux location API",
            Self::Gnss => "GNSS",
            Self::Network => "Network location",
            Self::WebNetwork => "WebView network",
            Self::Manual => "Manual",
        }
    }

    pub fn native_source(self) -> Option<i32> {
        match self {
            Self::Auto | Self::Native => Some(0),
            Self::Gnss => Some(1),
            Self::Network => Some(2),
            Self::Serial | Self::Radio | Self::WebNetwork | Self::Manual => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum ReportingRate {
    Realtime,
    VeryFast,
    Fast,
    #[default]
    Default,
    Slow,
    BatterySaver,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LocationPowerMode {
    #[default]
    Adaptive,
    BatterySaver,
    Continuous,
}

impl LocationPowerMode {
    pub const ALL: &'static [Self] = &[Self::Adaptive, Self::BatterySaver, Self::Continuous];

    pub fn label(self) -> &'static str {
        match self {
            Self::Adaptive => "Adaptive",
            Self::BatterySaver => "Battery saver",
            Self::Continuous => "Continuous",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Adaptive => "Live while active, reduced in background",
            Self::BatterySaver => "At least 30-second fixes with shorter GNSS wakeups",
            Self::Continuous => "Highest responsiveness and battery use",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Adaptive => "AUTO",
            Self::BatterySaver => "SAVE",
            Self::Continuous => "LIVE",
        }
    }

    pub fn native_code(self) -> i32 {
        match self {
            Self::Adaptive => 0,
            Self::BatterySaver => 1,
            Self::Continuous => 2,
        }
    }
}

impl ReportingRate {
    pub const ALL: &'static [ReportingRate] = &[
        ReportingRate::Realtime,
        ReportingRate::VeryFast,
        ReportingRate::Fast,
        ReportingRate::Default,
        ReportingRate::Slow,
        ReportingRate::BatterySaver,
        ReportingRate::Manual,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::Realtime => "Realtime (1 s)",
            Self::VeryFast => "Very fast (30 s)",
            Self::Fast => "Fast (1 min)",
            Self::Default => "Default (5 min)",
            Self::Slow => "Slow (10 min)",
            Self::BatterySaver => "Battery saver (15 min)",
            Self::Manual => "Manual",
        }
    }

    pub fn interval_seconds(&self, manual: u32) -> u32 {
        match self {
            Self::Realtime => 1,
            Self::VeryFast => 30,
            Self::Fast => 60,
            Self::Default => 300,
            Self::Slow => 600,
            Self::BatterySaver => 900,
            Self::Manual => manual.max(1),
        }
    }
}
