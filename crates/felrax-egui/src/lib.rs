//! Egui-based map interface, rendering, and application panels for Felrax.

mod map;
mod ui;
mod ui_runtime;
#[cfg(feature = "milgraphics")]
pub mod waypoints;

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
mod desktop_notifications;
#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
mod desktop_tray;

pub use crate::ui::{FelraxUi, MapTileTasks, UiState, UiStateHandle};
pub use crate::ui::{
    KeyboardHost, KeyboardState, clear_keyboard_host, install_keyboard_host,
    keyboard_editing_active, keyboard_host, keyboard_inset_bottom_px, platform_safe_insets_px,
    set_platform_safe_insets_px,
};
pub use crate::ui_runtime::UiRuntime;
use eframe::egui::Ui;
use galileo::error::GalileoError;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use thiserror::Error;

#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
pub use crate::desktop_tray::{set_wayland_window, shutdown_tray, wait_for_window_reopen};

#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
use parking_lot::Condvar;

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);
static WINDOW_CONTEXT: Mutex<Option<eframe::egui::Context>> = Mutex::new(None);
static MEMORY_TRIM_REQUEST: AtomicU8 = AtomicU8::new(0);
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
static SHOW_WINDOW_REQUESTED: AtomicBool = AtomicBool::new(false);
#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
static WINDOW_WAKE: Condvar = Condvar::new();

/// Ask the UI runtime to release cached memory and schedule a redraw. Repeated requests are
/// coalesced until the UI handles them. `aggressive` asks platform caches to release more data when
/// memory pressure is high.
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
    #[cfg(all(
        feature = "desktop-tray",
        not(target_os = "android"),
        not(target_arch = "wasm32")
    ))]
    {
        let _guard = WINDOW_CONTEXT.lock();
        WINDOW_WAKE.notify_all();
    }
    if let Some(context) = window_context() {
        context.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
        context.request_repaint();
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
/// Show the desktop Felrax window, including when the request arrives before UI startup.
pub fn request_show_main_window() {
    let context = {
        let guard = WINDOW_CONTEXT.lock();
        let defer_show = guard.is_none();
        #[cfg(feature = "desktop-tray")]
        let defer_show = defer_show || desktop_tray::window_closed_to_tray();

        if defer_show {
            SHOW_WINDOW_REQUESTED.store(true, Ordering::Release);
            #[cfg(feature = "desktop-tray")]
            WINDOW_WAKE.notify_all();
            None
        } else {
            guard.clone()
        }
    };
    if let Some(context) = context {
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
    let mut context = WINDOW_CONTEXT.lock();
    desktop_tray::mark_window_closed_to_tray();
    *context = None;
}

#[cfg(all(
    feature = "desktop-tray",
    not(target_os = "android"),
    not(target_arch = "wasm32")
))]
pub(crate) fn wait_for_show_or_shutdown() -> bool {
    let mut guard = WINDOW_CONTEXT.lock();
    while !shutdown_requested() && !SHOW_WINDOW_REQUESTED.load(Ordering::Acquire) {
        WINDOW_WAKE.wait(&mut guard);
    }
    !shutdown_requested()
}

pub(crate) fn register_shutdown_context(context: eframe::egui::Context) {
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    let show_requested = {
        let mut current = WINDOW_CONTEXT.lock();
        #[cfg(feature = "desktop-tray")]
        desktop_tray::mark_window_open();
        *current = Some(context.clone());
        SHOW_WINDOW_REQUESTED.swap(false, Ordering::AcqRel)
    };
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    {
        *WINDOW_CONTEXT.lock() = Some(context.clone());
    }
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    if show_requested {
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
        self.show_ui(ui);
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        capture_terrain_preview(ui.ctx());
    }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn capture_terrain_preview(ctx: &eframe::egui::Context) {
    use std::{
        sync::{
            OnceLock,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    static PATH: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    let Some(path) = PATH.get_or_init(|| {
        std::env::var_os("FELRAX_3D_PREVIEW")?;
        std::env::var_os("FELRAX_3D_PREVIEW_PNG").map(std::path::PathBuf::from)
    }) else {
        return;
    };
    static START: OnceLock<Instant> = OnceLock::new();
    static REQUESTED: AtomicBool = AtomicBool::new(false);
    let remaining =
        Duration::from_secs(25).saturating_sub(START.get_or_init(Instant::now).elapsed());
    if !remaining.is_zero() {
        ctx.request_repaint_after(remaining);
    } else if !REQUESTED.swap(true, Ordering::Relaxed) {
        let path = path.clone();
        ctx.request_screenshot(move |image| {
            let [width, height] = image.size;
            let rgba: Vec<u8> = image
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_array())
                .collect();
            if let Err(error) = image::save_buffer(
                path,
                &rgba,
                width as u32,
                height as u32,
                image::ColorType::Rgba8,
            ) {
                log::warn!("Unable to save terrain preview: {error}");
            }
        });
    }
}
