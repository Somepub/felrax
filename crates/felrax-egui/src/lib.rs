mod map;
mod ui;
mod ui_runtime;
mod util;

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
mod desktop_notifications;

#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
mod desktop_tray;

pub use crate::ui::{FelraxUi, UiState, UiStateHandle};
pub use crate::ui::{
    KeyboardHost, KeyboardState, clear_keyboard_host, install_keyboard_host,
    keyboard_editing_active, keyboard_host, keyboard_inset_bottom_px,
};
pub use crate::ui_runtime::UiRuntime;

use eframe::egui::Ui;
use galileo::error::GalileoError;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, AtomicU8, Ordering},
};
use thiserror::Error;

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);
static SHUTDOWN_CONTEXT: OnceLock<eframe::egui::Context> = OnceLock::new();
static MEMORY_TRIM_REQUEST: AtomicU8 = AtomicU8::new(0);
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
static SHOW_WINDOW_REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn request_memory_trim(aggressive: bool) {
    MEMORY_TRIM_REQUEST.fetch_max(if aggressive { 2 } else { 1 }, Ordering::AcqRel);
    request_repaint();
}

pub(crate) fn take_memory_trim_request() -> u8 {
    MEMORY_TRIM_REQUEST.swap(0, Ordering::AcqRel)
}

pub fn request_shutdown() {
    SHUTDOWN_REQUESTED.store(true, Ordering::Release);
    if let Some(context) = SHUTDOWN_CONTEXT.get() {
        context.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
        context.request_repaint();
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
pub fn request_show_main_window() {
    if let Some(context) = SHUTDOWN_CONTEXT.get() {
        desktop_notifications::show_window(context);
        return;
    }

    SHOW_WINDOW_REQUESTED.store(true, Ordering::Release);
    if let Some(context) = SHUTDOWN_CONTEXT.get()
        && SHOW_WINDOW_REQUESTED.swap(false, Ordering::AcqRel)
    {
        desktop_notifications::show_window(context);
    }
}

pub fn request_repaint() {
    if let Some(context) = SHUTDOWN_CONTEXT.get() {
        context.request_repaint();
    }
}

pub(crate) fn shutdown_requested() -> bool {
    SHUTDOWN_REQUESTED.load(Ordering::Acquire)
}

pub(crate) fn register_shutdown_context(context: eframe::egui::Context) {
    let _ = SHUTDOWN_CONTEXT.set(context.clone());
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    if SHOW_WINDOW_REQUESTED.swap(false, Ordering::AcqRel) {
        desktop_notifications::show_window(&context);
    }
}

#[derive(Debug, Error)]
pub enum UiError {
    #[error(transparent)]
    Galileo(#[from] GalileoError),

    #[error("Missing required field: {0}")]
    MissingField(&'static str),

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
