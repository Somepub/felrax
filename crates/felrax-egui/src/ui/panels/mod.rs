//! Application settings and operational application panels.

mod about;
mod codex;
mod feature_tools;
mod groups;
mod map_objects;
mod network_monitor;
#[cfg(not(target_arch = "wasm32"))]
mod notifications;
mod object_info;
mod plugins;
#[cfg(not(target_arch = "wasm32"))]
mod power_profiler;
mod servers;
mod settings;
mod tiles;
mod track_history;

#[cfg(target_arch = "wasm32")]
type BrowserTakImportResult =
    Result<Option<(String, Vec<felrax_core::tak::TakServerImport>)>, String>;
#[cfg(target_arch = "wasm32")]
type BrowserTakImportReceiver = crossbeam_channel::Receiver<BrowserTakImportResult>;

#[cfg(not(target_arch = "wasm32"))]
mod camera;

#[cfg(not(target_arch = "wasm32"))]
pub use camera::CameraFeedPanel;

pub use about::AboutPanel;
pub use codex::CodexPanel;
pub(crate) use codex::show_first_launch_prompt;
pub use feature_tools::{FeatureToolsPanel, FeatureToolsPickerResult};
pub(crate) use feature_tools::{add_map_action_color, paint_add_map_action_preview};
pub use groups::GroupsPanel;
pub use map_objects::MapObjectsPanel;
pub(crate) use map_objects::paint_pli_symbol_preview;
pub use network_monitor::NetworkMonitorPanel;
#[cfg(not(target_arch = "wasm32"))]
pub use notifications::NotificationsPanel;
pub use object_info::ObjectInfoPanel;
pub use plugins::PluginsPanel;
#[cfg(not(target_arch = "wasm32"))]
pub use power_profiler::PowerProfilerPanel;
pub use settings::{SettingsPanel, SettingsPanelDependencies};
pub use tiles::TileSwitch;
pub(crate) use tiles::{ACTIVE_LOCAL_TILE_ID, LOCAL_TILES_ID};
pub use track_history::TrackHistoryPanel;
