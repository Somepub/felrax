mod map;
mod storage;
mod ui;
mod util;

use crate::ui::STORAGE_KEY;
pub use crate::ui::{FelraxUi, UiState, UiStateHandle};

use eframe::egui::Ui;
use galileo::error::GalileoError;
use thiserror::Error;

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
