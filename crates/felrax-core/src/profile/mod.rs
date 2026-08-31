mod groups;
mod identity;
mod settings;
mod storage;

#[cfg(target_arch = "wasm32")]
pub(crate) mod web_store;

pub use groups::Groups;
pub use identity::Identity;
pub(crate) use identity::uid_for_public_key;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
pub use settings::{
    CoordinateFormat, LocationMode, ManualIntervalUnit, MapTilePreference, NativeLocationPlatform,
    ReportingRate, ScreenOrientation, Settings, TileCacheLimit,
};
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
pub use storage::{ProfileStoreHandle, load_profile_store};

#[cfg(target_arch = "wasm32")]
pub use storage::{ProfileStoreHandle, WasmProfileStorage, load_profile_store_wasm};

pub type ProfileHandle = Arc<RwLock<LocalProfile>>;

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
    pub identity: Identity,
    pub settings: Settings,
    pub groups: Groups,
    #[serde(default)]
    pub map_camera: Option<MapCamera>,
}

impl Default for LocalProfile {
    fn default() -> Self {
        Self {
            identity: Identity::generate(),
            settings: Settings::default(),
            groups: Groups::default(),
            map_camera: None,
        }
    }
}
