mod map;
mod storage;
mod ui;
mod ui_runtime;
mod util;

use crate::ui::STORAGE_KEY;
pub use crate::ui::{FelraxUi, UiState, UiStateHandle};
pub use crate::ui_runtime::UiRuntime;
pub use crate::ui::{
    clear_keyboard_host, install_keyboard_host, keyboard_editing_active,
    keyboard_host, keyboard_inset_bottom_px, KeyboardHost, KeyboardState,
};

use eframe::egui::Ui;
use galileo::error::GalileoError;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};
use thiserror::Error;

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);
static SHUTDOWN_CONTEXT: OnceLock<eframe::egui::Context> = OnceLock::new();

pub fn request_shutdown() {
    SHUTDOWN_REQUESTED.store(true, Ordering::Release);
    request_repaint();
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
    let _ = SHUTDOWN_CONTEXT.set(context);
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
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.save_map_camera();
        self.sync_storage();
        eframe::set_value(storage, STORAGE_KEY, &self.get_storage());
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        #[cfg(feature = "hotreload")]
        {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                subsecond::call(|| {
                    self.update_inner(ui, frame);
                });
            }));

            if let Err(err) = result {
                log::error!("hotreload update panic: {err:?}");
            }
        }

        #[cfg(not(feature = "hotreload"))]
        {
            self.update_inner(ui, frame);
        }
    }
}
