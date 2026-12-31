//! Persisted application preferences, location policy, server configuration, and UI choices.

mod location;
mod notifications;
mod preferences;
mod servers;

pub use location::{LocationMode, LocationPowerMode, NativeLocationPlatform, ReportingRate};
pub use notifications::{NotificationSettings, PliSymbolSettings, PliSymbolStyle};
pub use preferences::{
    CoordinateFormat, LocalTileFormat, LocalTileSource, ManualIntervalUnit, MapTilePreference,
    ScreenOrientation, TileCacheLimit,
};
pub use servers::{
    FelraxServer, TakServer, TakServerConnectionState, TakServerContact, TakServerGroup,
    TakServerGroupStatus, TakServerMission, TakServerMissionContent, TakServerProtocol,
    TakServerStatus,
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Whether the first-launch guide invitation has already been answered.
    #[serde(default)]
    pub guide_tour_seen: bool,

    #[serde(default = "default_location_enabled")]
    pub location_enabled: bool,

    #[serde(default)]
    pub location_mode: LocationMode,

    #[serde(default = "default_true")]
    pub manual_location_device_override: bool,

    #[serde(default)]
    pub manual_location_resume_mode: LocationMode,

    #[serde(default = "default_native_location_available")]
    pub native_location_available: bool,
    #[serde(default = "default_native_gnss_available")]
    pub native_gnss_available: bool,
    #[serde(default)]
    pub native_location_platform: NativeLocationPlatform,

    #[serde(default = "default_gpsd_address")]
    pub linux_gpsd_address: String,

    #[serde(default)]
    pub serial_gps_port: String,

    #[serde(default = "default_serial_gps_baud_rate")]
    pub serial_gps_baud_rate: u32,

    #[serde(default = "default_radio_gnss_port")]
    pub radio_gnss_port: u16,

    #[serde(default = "default_location_api_url")]
    pub linux_location_api_url: String,

    #[serde(default)]
    pub reporting_rate: ReportingRate,

    #[serde(default)]
    pub location_power_mode: LocationPowerMode,

    #[serde(default)]
    pub location_smart_movement: bool,

    #[serde(default)]
    pub pli_symbol: PliSymbolSettings,

    #[serde(default = "default_manual_interval")]
    pub manual_interval_seconds: u32,

    #[serde(default)]
    pub manual_interval_unit: ManualIntervalUnit,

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

    #[serde(default)]
    pub marker_sizes: crate::map::MarkerSizes,

    #[serde(default)]
    pub hide_overlapping_map_objects: bool,

    #[serde(default = "default_true")]
    pub show_favorites: bool,

    #[serde(default)]
    pub show_fps_widget: bool,

    #[serde(default)]
    pub notifications: NotificationSettings,

    #[serde(default = "default_true")]
    pub confirm_map_object_delete: bool,

    #[serde(default)]
    pub active_map_tile: Option<MapTilePreference>,

    #[serde(default)]
    pub local_tile_sources: Vec<LocalTileSource>,

    #[serde(default)]
    pub online_map_sources: Vec<super::OnlineMapSource>,

    #[serde(default)]
    pub tak_servers: Vec<TakServer>,

    #[serde(default)]
    pub felrax_servers: Vec<FelraxServer>,

    #[serde(default)]
    pub tile_cache_limit: TileCacheLimit,

    #[serde(
        default = "default_true",
        alias = "localDataCacheEnabled",
        alias = "local_data_cache_enabled"
    )]
    pub server_replay_cache_enabled: bool,

    #[serde(default = "default_true")]
    pub tak_objects_persistent: bool,

    #[cfg(target_os = "android")]
    #[serde(default)]
    pub screen_orientation: ScreenOrientation,

    #[cfg(target_os = "android")]
    #[serde(default)]
    pub edge_to_edge_map: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            guide_tour_seen: false,
            location_enabled: default_location_enabled(),
            location_mode: LocationMode::default(),
            manual_location_device_override: true,
            manual_location_resume_mode: LocationMode::default(),
            native_location_available: default_native_location_available(),
            native_gnss_available: default_native_gnss_available(),
            native_location_platform: native_location_platform(),
            linux_gpsd_address: default_gpsd_address(),
            serial_gps_port: String::new(),
            serial_gps_baud_rate: default_serial_gps_baud_rate(),
            radio_gnss_port: default_radio_gnss_port(),
            linux_location_api_url: default_location_api_url(),
            reporting_rate: ReportingRate::Default,
            location_power_mode: LocationPowerMode::Adaptive,
            location_smart_movement: false,
            pli_symbol: PliSymbolSettings::default(),
            manual_interval_seconds: 30,
            manual_interval_unit: ManualIntervalUnit::Seconds,
            coordinate_format: CoordinateFormat::DecimalDegrees,
            show_map_controls: true,
            show_info_overlay: true,
            show_scale_bar: true,
            show_map_grid: false,
            marker_sizes: Default::default(),
            hide_overlapping_map_objects: false,
            show_favorites: true,
            show_fps_widget: false,
            notifications: NotificationSettings::default(),
            confirm_map_object_delete: true,
            active_map_tile: None,
            local_tile_sources: Vec::new(),
            online_map_sources: Vec::new(),
            tak_servers: Vec::new(),
            felrax_servers: vec![FelraxServer::public_default()],
            tile_cache_limit: TileCacheLimit::default(),
            server_replay_cache_enabled: true,
            tak_objects_persistent: true,
            #[cfg(target_os = "android")]
            screen_orientation: ScreenOrientation::Auto,
            #[cfg(target_os = "android")]
            edge_to_edge_map: false,
        }
    }
}

fn default_manual_interval() -> u32 {
    30
}

fn default_location_enabled() -> bool {
    cfg!(not(target_arch = "wasm32"))
}

fn default_native_location_available() -> bool {
    cfg!(not(target_arch = "wasm32"))
}

fn default_native_gnss_available() -> bool {
    cfg!(any(target_os = "android", target_os = "linux"))
}

fn native_location_platform() -> NativeLocationPlatform {
    if cfg!(target_os = "android") {
        NativeLocationPlatform::Android
    } else if cfg!(target_os = "windows") {
        NativeLocationPlatform::Windows
    } else if cfg!(target_os = "linux") {
        NativeLocationPlatform::Linux
    } else {
        NativeLocationPlatform::None
    }
}

impl Settings {
    pub fn ensure_public_felrax_server(&mut self) -> bool {
        if self
            .felrax_servers
            .iter()
            .any(FelraxServer::is_public_server)
        {
            return false;
        }
        self.felrax_servers.push(FelraxServer::public_default());
        true
    }

    pub fn location_interval_seconds(&self) -> u32 {
        if self.reporting_rate != ReportingRate::Manual {
            return self
                .reporting_rate
                .interval_seconds(self.manual_interval_seconds);
        }
        match self.manual_interval_unit {
            ManualIntervalUnit::Seconds => self.manual_interval_seconds.max(1),
            ManualIntervalUnit::Minutes => self.manual_interval_seconds.max(1).saturating_mul(60),
        }
    }

    pub fn location_movement_threshold_meters(&self) -> f64 {
        match self.reporting_rate {
            ReportingRate::Realtime => 2.0,
            ReportingRate::VeryFast => 2.5,
            ReportingRate::Fast => 3.0,
            ReportingRate::Default => 3.0,
            ReportingRate::Slow | ReportingRate::BatterySaver | ReportingRate::Manual => 3.0,
        }
    }

    pub fn location_max_silence_seconds(&self) -> u64 {
        let interval = self.location_interval_seconds() as u64;
        if !self.location_smart_movement {
            return interval;
        }
        match self.reporting_rate {
            ReportingRate::Realtime => 30,
            ReportingRate::VeryFast => 120,
            ReportingRate::Fast => 300,
            ReportingRate::Default | ReportingRate::Slow | ReportingRate::BatterySaver => interval,
            ReportingRate::Manual => interval.max(30),
        }
    }

    pub fn apply_platform_location_capabilities(&mut self) {
        self.native_location_available = cfg!(not(target_arch = "wasm32"));
        self.native_gnss_available = cfg!(any(target_os = "android", target_os = "linux"));
        self.native_location_platform = native_location_platform();
        #[cfg(any(target_os = "android", target_os = "linux"))]
        if self.location_mode == LocationMode::Native {
            self.location_mode = LocationMode::Auto;
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_gpsd_address() -> String {
    "127.0.0.1:2947".to_owned()
}

fn default_serial_gps_baud_rate() -> u32 {
    9600
}

fn default_radio_gnss_port() -> u16 {
    4350
}

pub(crate) fn default_location_api_url() -> String {
    "http://ip-api.com/json/{query}".to_owned()
}

#[cfg(test)]
mod tests {
    use super::{
        LocationMode, LocationPowerMode, ManualIntervalUnit, NotificationSettings, ReportingRate,
        Settings, TileCacheLimit,
    };
    use crate::notifications::NotificationKind;
    #[test]
    fn location_modes_map_to_one_acquisition_path() {
        assert_eq!(LocationMode::Auto.native_source(), Some(0));
        assert_eq!(LocationMode::Native.native_source(), Some(0));
        assert_eq!(LocationMode::Gnss.native_source(), Some(1));
        assert_eq!(LocationMode::Network.native_source(), Some(2));
        assert_eq!(LocationMode::WebNetwork.native_source(), None);
        assert_eq!(LocationMode::Manual.native_source(), None);
    }

    #[test]
    fn radio_gnss_default_port_is_4350() {
        assert_eq!(Settings::default().radio_gnss_port, 4350);
    }

    #[test]
    fn reporting_rates_match_requested_intervals() {
        assert_eq!(ReportingRate::Realtime.interval_seconds(99), 1);
        assert_eq!(ReportingRate::VeryFast.interval_seconds(99), 30);
        assert_eq!(ReportingRate::Fast.interval_seconds(99), 60);
        assert_eq!(ReportingRate::Default.interval_seconds(99), 300);
        assert_eq!(ReportingRate::Slow.interval_seconds(99), 600);
        assert_eq!(ReportingRate::BatterySaver.interval_seconds(99), 900);
    }

    #[test]
    fn manual_interval_supports_seconds_and_minutes() {
        let mut settings = Settings {
            reporting_rate: ReportingRate::Manual,
            manual_interval_seconds: 2,
            ..Default::default()
        };
        assert_eq!(settings.location_interval_seconds(), 2);
        settings.manual_interval_unit = ManualIntervalUnit::Minutes;
        assert_eq!(settings.location_interval_seconds(), 120);
    }

    #[test]
    fn location_power_modes_have_stable_native_codes() {
        assert_eq!(LocationPowerMode::Adaptive.native_code(), 0);
        assert_eq!(LocationPowerMode::BatterySaver.native_code(), 1);
        assert_eq!(LocationPowerMode::Continuous.native_code(), 2);
        assert_eq!(
            Settings::default().location_power_mode,
            LocationPowerMode::Adaptive
        );
    }

    #[test]
    fn tile_cache_limits_have_expected_budgets() {
        assert_eq!(TileCacheLimit::default(), TileCacheLimit::Unlimited);
        assert_eq!(TileCacheLimit::Mb256.bytes(), Some(256 * 1024 * 1024));
        assert_eq!(TileCacheLimit::Mb500.bytes(), Some(500 * 1024 * 1024));
        assert_eq!(TileCacheLimit::Gb1.bytes(), Some(1024 * 1024 * 1024));
        assert_eq!(TileCacheLimit::Unlimited.bytes(), None);
    }

    #[test]
    fn notification_settings_toggle_each_channel_separately() {
        let mut settings = NotificationSettings::default();
        assert!(settings.allows(NotificationKind::Chat));
        settings.chat = false;
        assert!(!settings.allows(NotificationKind::Chat));
        assert!(settings.allows(NotificationKind::MapObject));
        settings.enabled = false;
        assert!(!settings.allows(NotificationKind::MapObject));
    }
}
