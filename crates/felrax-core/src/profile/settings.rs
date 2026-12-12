//! Persisted application preferences, location policy, server configuration, and UI choices.

use crate::{
    map::{VehicleModelCategory, VehicleModelIdentity},
    milsymbol::MilSymbolBuilderState,
    notifications::NotificationKind,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TakServerProtocol {
    #[default]
    Tcp,
    Ssl,
    Quic,
}

impl TakServerProtocol {
    pub const ALL: &'static [Self] = &[Self::Tcp, Self::Ssl, Self::Quic];

    pub const fn default_port(self) -> u16 {
        match self {
            Self::Tcp => 8087,
            Self::Ssl => 8089,
            Self::Quic => 8090,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Tcp => "TCP",
            Self::Ssl => "SSL/TLS",
            Self::Quic => "QUIC",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakServer {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    #[serde(default = "default_tak_api_port")]
    pub api_port: u16,
    #[serde(default)]
    pub protocol: TakServerProtocol,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub send_to_tak: bool,
    #[serde(default = "default_true")]
    pub receive_from_tak: bool,
    #[serde(default = "default_true")]
    pub send_location_to_tak: bool,
    #[serde(default = "default_true")]
    pub tak_broadcast_chat_enabled: bool,
    #[serde(default)]
    pub certificate_package: Option<Vec<u8>>,
    #[serde(default)]
    pub certificate_package_name: Option<String>,
    #[serde(default)]
    pub verify_name: Option<String>,
    #[serde(default)]
    pub client_certificate_pem: Option<String>,
    #[serde(default)]
    pub client_private_key_pem: Option<String>,
    #[serde(default)]
    pub ca_certificate_pem: Option<String>,
    #[serde(default)]
    pub tak_callsign: Option<String>,
}

impl std::fmt::Debug for TakServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TakServer")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("api_port", &self.api_port)
            .field("protocol", &self.protocol)
            .field("enabled", &self.enabled)
            .field("send_to_tak", &self.send_to_tak)
            .field("receive_from_tak", &self.receive_from_tak)
            .field("send_location_to_tak", &self.send_location_to_tak)
            .field(
                "tak_broadcast_chat_enabled",
                &self.tak_broadcast_chat_enabled,
            )
            .field("certificate_package_name", &self.certificate_package_name)
            .field(
                "has_legacy_certificate_package",
                &self.certificate_package.is_some(),
            )
            .field("verify_name", &self.verify_name)
            .field(
                "has_client_certificate",
                &self.client_certificate_pem.is_some(),
            )
            .field(
                "has_client_private_key",
                &self.client_private_key_pem.is_some(),
            )
            .field("has_ca_certificate", &self.ca_certificate_pem.is_some())
            .field("tak_callsign", &self.tak_callsign)
            .finish()
    }
}

fn default_tak_api_port() -> u16 {
    0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakServerGroup {
    pub name: String,
    pub inbound: bool,
    pub outbound: bool,
    pub active_inbound: bool,
    pub active_outbound: bool,
    pub active: bool,
    pub distinguished_name: Option<String>,
    pub created: Option<String>,
    pub group_type: Option<String>,
    pub bitpos: Option<i32>,
    pub description: Option<String>,
    pub members: Vec<TakServerContact>,
    pub members_checked: bool,
    pub members_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TakServerGroupStatus {
    pub checked: bool,
    pub groups: Vec<TakServerGroup>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TakServerConnectionState {
    #[default]
    Disabled,
    Connecting,
    Connected,
    Reconnecting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakServerContact {
    pub uid: String,
    pub callsign: String,
    pub last_status: Option<String>,
    pub last_event_time: Option<String>,
    pub platform: Option<String>,
    pub version: Option<String>,
    pub device_type: Option<String>,
    pub groups: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakServerMission {
    pub name: String,
    pub description: Option<String>,
    pub guid: Option<String>,
    pub last_edited: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakServerMissionContent {
    pub name: String,
    pub hash: String,
    pub size: Option<u64>,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TakServerStatus {
    pub connection: TakServerConnectionState,
    pub last_error: Option<String>,
    pub connected_at: Option<u64>,
    pub last_received_at: Option<u64>,
    pub last_sent_at: Option<u64>,
    pub pending_outbound: usize,
    pub dropped_outbound: u64,
    pub groups: TakServerGroupStatus,
    pub contacts_checked: bool,
    pub contacts: Vec<TakServerContact>,
    pub contacts_error: Option<String>,
    pub missions_checked: bool,
    pub missions: Vec<TakServerMission>,
    pub missions_error: Option<String>,
    pub mission_contents: std::collections::BTreeMap<String, Vec<TakServerMissionContent>>,
    pub package_directory: Option<String>,
}

impl TakServer {
    pub fn address(&self) -> String {
        if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FelraxServer {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    #[serde(default)]
    pub enabled: bool,
}

impl std::fmt::Debug for FelraxServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FelraxServer")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("endpoint", &self.endpoint)
            .field("enabled", &self.enabled)
            .finish()
    }
}

impl FelraxServer {
    pub fn connection_scope(&self, device_signing_public_key: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update((self.id.len() as u64).to_be_bytes());
        hasher.update(self.id.as_bytes());
        let endpoint = self.normalized_endpoint();
        hasher.update((endpoint.len() as u64).to_be_bytes());
        hasher.update(endpoint.as_bytes());
        hasher.update((device_signing_public_key.len() as u64).to_be_bytes());
        hasher.update(device_signing_public_key);
        let digest = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        format!("{}::connection-{digest}", self.id)
    }

    pub fn subscription_scope(&self, group_claims: &[String]) -> String {
        let mut hasher = Sha256::new();
        hasher.update((self.id.len() as u64).to_be_bytes());
        hasher.update(self.id.as_bytes());
        hasher.update((group_claims.len() as u64).to_be_bytes());
        for claim in group_claims {
            hasher.update((claim.len() as u64).to_be_bytes());
            hasher.update(claim.as_bytes());
        }
        let digest = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        format!("{}::subscription-{digest}", self.id)
    }

    /// Scope the cursor to the relay, device and visible group state so newly visible history
    /// can be fetched even when it predates the old cursor.
    pub fn replay_checkpoint_scope(
        &self,
        group_ids: &[Vec<u8>],
        replay_group_state: &[u8],
        device_signing_public_key: &[u8],
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.normalized_endpoint().as_bytes());
        hasher.update((group_ids.len() as u64).to_be_bytes());
        for group_id in group_ids {
            hasher.update((group_id.len() as u64).to_be_bytes());
            hasher.update(group_id);
        }
        hasher.update((replay_group_state.len() as u64).to_be_bytes());
        hasher.update(replay_group_state);
        hasher.update((device_signing_public_key.len() as u64).to_be_bytes());
        hasher.update(device_signing_public_key);
        let digest = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        format!("{}::filter-{digest}", self.id)
    }

    pub const PUBLIC_ID: &'static str = "public-felrax";
    pub const PUBLIC_ENDPOINT: &'static str = "https://public.felrax.app";

    pub fn public_default() -> Self {
        Self {
            id: Self::PUBLIC_ID.to_owned(),
            name: "Public Felrax Server".to_owned(),
            endpoint: Self::PUBLIC_ENDPOINT.to_owned(),
            enabled: false,
        }
    }

    pub fn is_public_server(&self) -> bool {
        self.id == Self::PUBLIC_ID
            || self
                .normalized_endpoint()
                .eq_ignore_ascii_case(Self::PUBLIC_ENDPOINT)
    }

    pub fn normalized_endpoint(&self) -> String {
        let endpoint = self.endpoint.trim().trim_end_matches('/');
        if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
            endpoint.to_owned()
        } else {
            format!("http://{endpoint}")
        }
    }

    pub fn websocket_endpoint(endpoint: &str) -> Option<String> {
        let endpoint = endpoint.trim();
        let mut url = if endpoint.contains("://") {
            url::Url::parse(endpoint).ok()?
        } else {
            url::Url::parse(&format!("http://{endpoint}")).ok()?
        };
        if url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return None;
        }
        let scheme = match url.scheme() {
            "http" | "ws" => "ws",
            "https" | "wss" => "wss",
            _ => return None,
        };
        url.set_scheme(scheme).ok()?;
        let path = url.path().trim_end_matches('/');
        if !path.ends_with("/v1/ws") {
            let path = format!("{path}/v1/ws");
            url.set_path(&path);
        } else if path.len() != url.path().len() {
            let path = path.to_owned();
            url.set_path(&path);
        }
        Some(url.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapTilePreference {
    Online(String),
    Local(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocalTileFormat {
    Mbtiles,
    Pmtiles,
    Directory,
}

impl LocalTileFormat {
    pub const ALL: [Self; 2] = [Self::Mbtiles, Self::Pmtiles];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Mbtiles => "MBTiles",
            Self::Pmtiles => "PMTiles",
            Self::Directory => "XYZ Directory",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalTileSource {
    pub id: String,
    pub name: String,
    pub path: String,
    pub format: LocalTileFormat,
    pub size_mb: u64,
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
        native_location_platform()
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PliSymbolStyle {
    #[default]
    Hexagon,
    Milsymbol,
    Dot,
    PhosphorIcon,
    VehicleModel,
}

impl PliSymbolStyle {
    pub const ALL: &'static [Self] = &[
        Self::Hexagon,
        Self::Milsymbol,
        Self::Dot,
        Self::PhosphorIcon,
        Self::VehicleModel,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hexagon => "Hexagon",
            Self::Milsymbol => "Milsymbol",
            Self::Dot => "Dot",
            Self::PhosphorIcon => "Icons",
            Self::VehicleModel => "Vehicles",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PliSymbolSettings {
    #[serde(default)]
    pub style: PliSymbolStyle,
    #[serde(default)]
    pub milsymbol_builder: MilSymbolBuilderState,
    #[serde(default = "default_pli_phosphor_icon")]
    pub phosphor_icon: String,
    #[serde(default = "default_pli_vehicle_model")]
    pub vehicle_model: String,
}

impl Default for PliSymbolSettings {
    fn default() -> Self {
        Self {
            style: PliSymbolStyle::default(),
            milsymbol_builder: MilSymbolBuilderState::default(),
            phosphor_icon: default_pli_phosphor_icon(),
            vehicle_model: default_pli_vehicle_model(),
        }
    }
}

fn default_pli_phosphor_icon() -> String {
    "map-pin".to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationSettings {
    #[serde(default = "default_notifications_enabled")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub map_objects: bool,
    #[serde(default = "default_true")]
    pub chat: bool,
    #[serde(default = "default_true")]
    pub group_invites: bool,
    #[serde(default = "default_true")]
    pub group_changes: bool,
    #[serde(default = "default_true")]
    pub video_streams: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            enabled: default_notifications_enabled(),
            map_objects: true,
            chat: true,
            group_invites: true,
            group_changes: true,
            video_streams: true,
        }
    }
}

fn default_notifications_enabled() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        true
    }
}

impl NotificationSettings {
    pub fn allows(&self, kind: NotificationKind) -> bool {
        self.enabled
            && match kind {
                NotificationKind::MapObject => self.map_objects,
                NotificationKind::Chat => self.chat,
                NotificationKind::GroupInvite => self.group_invites,
                NotificationKind::GroupChange => self.group_changes,
                NotificationKind::VideoStream => self.video_streams,
            }
    }
}

fn default_pli_vehicle_model() -> String {
    VehicleModelIdentity {
        category: VehicleModelCategory::Aircraft,
        name: "A-10".to_owned(),
        course_degrees: None,
    }
    .icon_identifier()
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ManualIntervalUnit {
    #[default]
    Seconds,
    Minutes,
}

impl ManualIntervalUnit {
    pub const ALL: &'static [Self] = &[Self::Seconds, Self::Minutes];

    pub fn label(self) -> &'static str {
        match self {
            Self::Seconds => "Seconds",
            Self::Minutes => "Minutes",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CoordinateFormat {
    #[default]
    DecimalDegrees,
    DegreesMinutes,
    Mgrs,
    Utm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TileCacheLimit {
    #[default]
    Unlimited,
    Mb256,
    Mb500,
    Gb1,
}

impl TileCacheLimit {
    pub const ALL: &'static [Self] = &[Self::Unlimited, Self::Mb256, Self::Mb500, Self::Gb1];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mb256 => "256 MB",
            Self::Mb500 => "500 MB",
            Self::Gb1 => "1 GB",
            Self::Unlimited => "Unlimited",
        }
    }

    pub fn bytes(self) -> Option<u64> {
        match self {
            Self::Mb256 => Some(256 * 1024 * 1024),
            Self::Mb500 => Some(500 * 1024 * 1024),
            Self::Gb1 => Some(1024 * 1024 * 1024),
            Self::Unlimited => None,
        }
    }
}

impl CoordinateFormat {
    pub const ALL: &'static [CoordinateFormat] = &[
        CoordinateFormat::DecimalDegrees,
        CoordinateFormat::DegreesMinutes,
        CoordinateFormat::Mgrs,
        CoordinateFormat::Utm,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DecimalDegrees => "Latitude / longitude",
            Self::DegreesMinutes => "Degrees / minutes",
            Self::Mgrs => "MGRS",
            Self::Utm => "UTM",
        }
    }
}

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
        LocationMode, LocationPowerMode, ManualIntervalUnit, NotificationKind,
        NotificationSettings, ReportingRate, Settings, TileCacheLimit,
    };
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
    fn notification_settings_have_independent_switches() {
        let mut settings = NotificationSettings::default();
        assert!(settings.allows(NotificationKind::Chat));
        settings.chat = false;
        assert!(!settings.allows(NotificationKind::Chat));
        assert!(settings.allows(NotificationKind::MapObject));
        settings.enabled = false;
        assert!(!settings.allows(NotificationKind::MapObject));
    }
}
