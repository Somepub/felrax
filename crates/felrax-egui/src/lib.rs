//! Egui-based map interface, rendering, and application panels for Felrax.

mod map;
mod ui;
mod ui_runtime;

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
mod desktop_notifications;

#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
mod desktop_tray;

#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
pub use crate::desktop_tray::wait_for_window_reopen;
pub use crate::ui::{FelraxUi, UiState, UiStateHandle};
pub use crate::ui::{
    KeyboardHost, KeyboardState, clear_keyboard_host, install_keyboard_host,
    keyboard_editing_active, keyboard_host, keyboard_inset_bottom_px,
};
pub use crate::ui_runtime::UiRuntime;

use eframe::egui::Ui;
use galileo::error::GalileoError;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use thiserror::Error;

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);
static WINDOW_CONTEXT: Mutex<Option<eframe::egui::Context>> = Mutex::new(None);
static MEMORY_TRIM_REQUEST: AtomicU8 = AtomicU8::new(0);
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
static SHOW_WINDOW_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Ask the UI runtime to release cached memory and schedule a redraw.
///
/// Repeated requests are coalesced until the UI handles them. `aggressive` asks
/// platform caches to release more data when memory pressure is high.
pub fn request_memory_trim(aggressive: bool) {
    MEMORY_TRIM_REQUEST.fetch_max(if aggressive { 2 } else { 1 }, Ordering::AcqRel);
    request_repaint();
}

pub(crate) fn take_memory_trim_request() -> u8 {
    MEMORY_TRIM_REQUEST.swap(0, Ordering::AcqRel)
}

/// Ask the active Felrax UI to close and stop its runtime.
pub fn request_shutdown() {
    SHUTDOWN_REQUESTED.store(true, Ordering::Release);
    if let Some(context) = window_context() {
        context.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
        context.request_repaint();
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
/// Show the desktop Felrax window, including when the request arrives before UI startup.
pub fn request_show_main_window() {
    if let Some(context) = window_context() {
        desktop_notifications::show_window(&context);
        return;
    }

    SHOW_WINDOW_REQUESTED.store(true, Ordering::Release);
    if let Some(context) = window_context()
        && SHOW_WINDOW_REQUESTED.swap(false, Ordering::AcqRel)
    {
        desktop_notifications::show_window(&context);
    }
}

/// Schedule a repaint of the active Felrax UI, if it has started.
pub fn request_repaint() {
    if let Some(context) = window_context() {
        context.request_repaint();
    }
}

pub(crate) fn shutdown_requested() -> bool {
    SHUTDOWN_REQUESTED.load(Ordering::Acquire)
}

pub(crate) fn window_context() -> Option<eframe::egui::Context> {
    WINDOW_CONTEXT.lock().clone()
}

#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
pub(crate) fn clear_window_context() {
    *WINDOW_CONTEXT.lock() = None;
}

#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
pub(crate) fn show_window_requested() -> bool {
    SHOW_WINDOW_REQUESTED.load(Ordering::Acquire)
}

pub(crate) fn register_shutdown_context(context: eframe::egui::Context) {
    *WINDOW_CONTEXT.lock() = Some(context.clone());
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    if SHOW_WINDOW_REQUESTED.swap(false, Ordering::AcqRel) {
        desktop_notifications::show_window(&context);
    }
}

#[derive(Debug, Error)]
/// Errors returned while constructing or updating the Felrax UI.
pub enum UiError {
    /// A Galileo map or rendering operation failed.
    #[error(transparent)]
    Galileo(#[from] GalileoError),

    /// A required map or UI configuration value was absent.
    #[error("Missing required field: {0}")]
    MissingField(&'static str),

    /// The requested geometry cannot be represented by the UI.
    #[error("Unsupported geometry: {0}")]
    UnsupportedGeom(String),
}

impl eframe::App for FelraxUi {
    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        self.save_map_camera();
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        #[cfg(feature = "hotreload")]
        {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                subsecond::call(|| {
                    self.show_ui(ui);
                });
            }));

            if let Err(err) = result {
                log::error!("hotreload update panic: {err:?}");
            }
        }

        #[cfg(not(feature = "hotreload"))]
        {
            self.show_ui(ui);
        }
    }
}
