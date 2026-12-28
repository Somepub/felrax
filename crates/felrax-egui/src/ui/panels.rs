//! Application settings and operational application panels.

mod about;
mod codex;
mod feature_tools;
mod groups;
mod map_objects;
mod network_monitor;
mod object_info;
mod plugins;
mod servers;
mod settings;
pub(crate) mod tasks;
mod tiles;
mod track_history;

#[cfg(not(target_arch = "wasm32"))]
mod camera;
#[cfg(not(target_arch = "wasm32"))]
mod notifications;
#[cfg(not(target_arch = "wasm32"))]
mod power_profiler;

pub use about::AboutPanel;
pub use codex::CodexPanel;
pub(crate) use codex::show_first_launch_prompt;
pub use feature_tools::{FeatureToolsPanel, FeatureToolsPickerResult};
pub(crate) use feature_tools::{add_map_action_color, paint_add_map_action_preview};
pub use groups::GroupsPanel;
pub use map_objects::MapObjectsPanel;
pub(crate) use map_objects::paint_pli_symbol_preview;
pub use network_monitor::NetworkMonitorPanel;
pub use object_info::ObjectInfoPanel;
pub use plugins::PluginsPanel;
pub use settings::{SettingsPanel, SettingsPanelDependencies};
pub use tiles::TileSwitch;
pub(crate) use tiles::{ACTIVE_LOCAL_TILE_ID, LOCAL_TILES_ID};
pub use track_history::TrackHistoryPanel;

#[cfg(not(target_arch = "wasm32"))]
pub use camera::CameraFeedPanel;

#[cfg(not(target_arch = "wasm32"))]
pub use notifications::NotificationsPanel;

#[cfg(not(target_arch = "wasm32"))]
pub use power_profiler::PowerProfilerPanel;

#[cfg(target_arch = "wasm32")]
type BrowserTakImportResult =
    Result<Option<(String, Vec<felrax_core::tak::TakServerImport>)>, String>;
#[cfg(target_arch = "wasm32")]
type BrowserTakImportReceiver = crossbeam_channel::Receiver<BrowserTakImportResult>;
