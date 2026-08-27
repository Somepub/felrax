use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapTilePreference {
    Online(String),
    Local(String),
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CoordinateFormat {
    #[default]
    DecimalDegrees,
    Mgrs,
}

impl CoordinateFormat {
    pub const ALL: &'static [CoordinateFormat] =
        &[CoordinateFormat::DecimalDegrees, CoordinateFormat::Mgrs];

    pub fn label(self) -> &'static str {
        match self {
            Self::DecimalDegrees => "Latitude / longitude",
            Self::Mgrs => "MGRS",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_location_enabled")]
    pub location_enabled: bool,

    #[serde(default)]
    pub location_source: LocationSource,

    #[serde(default)]
    pub reporting_rate: ReportingRate,

    #[serde(default = "default_manual_interval")]
    pub manual_interval_seconds: u32,

    #[serde(default)]
    pub manual_location_reporting_rate: ReportingRate,

    #[serde(default = "default_manual_interval")]
    pub manual_location_interval_seconds: u32,

    #[serde(default)]
    pub coordinate_format: CoordinateFormat,

    #[serde(default = "default_true")]
    pub show_map_controls: bool,

    #[serde(default = "default_true")]
    pub show_info_overlay: bool,

    #[serde(default = "default_true")]
    pub show_scale_bar: bool,

    #[serde(default)]
    pub show_map_grid: bool,

    #[serde(default = "default_true")]
    pub show_favorites: bool,

    #[serde(default = "default_true")]
    pub confirm_map_object_delete: bool,

    #[serde(default)]
    pub active_map_tile: Option<MapTilePreference>,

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
            manual_location_reporting_rate: ReportingRate::Default,
            manual_location_interval_seconds: 30,
            coordinate_format: CoordinateFormat::DecimalDegrees,
            show_map_controls: true,
            show_info_overlay: true,
            show_scale_bar: true,
            show_map_grid: false,
            show_favorites: true,
            confirm_map_object_delete: true,
            active_map_tile: None,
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

fn default_true() -> bool {
    true
}
