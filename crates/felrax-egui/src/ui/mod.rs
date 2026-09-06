mod app;
mod camera_persistence;
mod components;
mod format;
mod map_interaction;
mod map_render;
mod panels;
mod platform;
pub use platform::keyboard::{
    clear_keyboard_host, install_keyboard_host, keyboard_editing_active, keyboard_host,
    keyboard_inset_bottom_px, KeyboardHost, KeyboardState,
};
mod state;
mod toast;
mod widget_margin;
mod widgets;

#[cfg(not(target_arch = "wasm32"))]
pub use panels::CameraFeedPanel;

pub use app::{FelraxUi, STORAGE_KEY};
pub use platform::margin::get_main_frame;
pub use state::{UiState, UiStateHandle};
