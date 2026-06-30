mod groups;
mod identity;
mod settings;
mod storage;

pub use groups::Groups;
pub use identity::Identity;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
pub use settings::{LocationSource, ReportingRate, ScreenOrientation, Settings};
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
pub use storage::{ProfileStoreHandle, load_profile_store};

#[cfg(target_arch = "wasm32")]
pub use storage::{ProfileStoreHandle, WasmProfileStorage, load_profile_store_wasm};

pub type ProfileHandle = Arc<RwLock<LocalProfile>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalProfile {
    pub identity: Identity,
    pub settings: Settings,
    pub groups: Groups,
}

impl Default for LocalProfile {
    fn default() -> Self {
        Self {
            identity: Identity::generate(),
            settings: Settings::default(),
            groups: Groups::default(),
        }
    }
}
