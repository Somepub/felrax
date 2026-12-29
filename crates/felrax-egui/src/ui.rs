//! Module definitions for reusable UI components.

mod app;
mod camera_persistence;
mod components;
mod format;
mod initialization;
mod maintenance;
mod map_interaction;
mod map_render;
mod map_widgets;
mod panel_host;
mod panels;
mod platform;
mod state;
mod tiles;
mod toast;
mod widget_margin;
mod widgets;

#[cfg(not(target_arch = "wasm32"))]
mod camera_polling;

pub use app::{FelraxUi, MapTileTasks};
pub use platform::keyboard::{
    KeyboardHost, KeyboardState, clear_keyboard_host, install_keyboard_host,
    keyboard_editing_active, keyboard_host, keyboard_inset_bottom_px, platform_safe_insets_px,
    set_platform_safe_insets_px,
};
pub use platform::margin::get_main_frame;
pub use state::{UiState, UiStateHandle};

#[cfg(not(target_arch = "wasm32"))]
pub use panels::CameraFeedPanel;
