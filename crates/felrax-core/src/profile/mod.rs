//! User profile, identity, group, and map source persistence.

mod groups;
mod identity;
mod map_sources;
pub use map_sources::{
    OnlineMapSource, RemoteTileLayer, RemoteTileRequest, normalized_template, validate_map_url,
};
mod settings;
mod storage;

pub use groups::Groups;
pub use identity::Identity;
pub(crate) use identity::{uid_for_public_key, wire_device_id_from_public_key};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
pub use settings::{
    CoordinateFormat, FelraxServer, LocalTileFormat, LocalTileSource, LocationMode,
    LocationPowerMode, ManualIntervalUnit, MapTilePreference, NativeLocationPlatform,
    NotificationSettings, PliSymbolSettings, PliSymbolStyle, ReportingRate, ScreenOrientation,
    Settings, TakServer, TakServerConnectionState, TakServerContact, TakServerGroup,
    TakServerGroupStatus, TakServerMission, TakServerMissionContent, TakServerProtocol,
    TakServerStatus, TileCacheLimit,
};
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
pub use storage::{ProfileStoreHandle, load_profile_store};

#[cfg(target_arch = "wasm32")]
pub use storage::{ProfileStoreHandle, WasmProfileStorage, load_profile_store_wasm};

pub type ProfileHandle = Arc<RwLock<LocalProfile>>;

pub const PROFILE_FORMAT_VERSION: u32 = 1;
pub const PROFILE_SCHEMA_VERSION: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MapCamera {
    pub latitude: f64,
    pub longitude: f64,
    pub zoom: f64,
}

impl MapCamera {
    pub fn is_valid(self) -> bool {
        self.latitude.is_finite()
            && (-90.0..=90.0).contains(&self.latitude)
            && self.longitude.is_finite()
            && (-180.0..=180.0).contains(&self.longitude)
            && self.zoom.is_finite()
            && (0.0..=30.0).contains(&self.zoom)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalProfile {
    #[serde(default = "default_profile_format_version")]
    pub format_version: u32,
    #[serde(default = "default_profile_schema_version")]
    pub schema_version: u32,
    pub identity: Identity,
    pub settings: Settings,
    pub groups: Groups,
    #[serde(default)]
    pub group_notifications: Vec<GroupNotification>,
    #[serde(default)]
    pub map_camera: Option<MapCamera>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GroupNotification {
    pub id: String,
    pub group_id: String,
    pub group_name: String,
    pub title: String,
    pub body: String,
    pub created_at: u64,
    #[serde(default)]
    pub read: bool,
}

impl Default for LocalProfile {
    fn default() -> Self {
        Self {
            format_version: PROFILE_FORMAT_VERSION,
            schema_version: PROFILE_SCHEMA_VERSION,
            identity: Identity::generate(),
            settings: Settings::default(),
            groups: Groups::default(),
            group_notifications: Vec::new(),
            map_camera: None,
        }
    }
}

fn default_profile_format_version() -> u32 {
    PROFILE_FORMAT_VERSION
}
fn default_profile_schema_version() -> u32 {
    1
}
