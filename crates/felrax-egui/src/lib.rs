mod storage;

pub mod map;
pub mod ui;
pub mod util;

pub use crate::ui::{
    CameraFeedPanel, CameraPanel, Chat, FelraxUi, GroupsPanel, GroupsSidebar, Info, MenuIcons,
    MenuToolbar, Plugins, PluginsPanel, ScaleBar, SettingsPanel, SmartSidebarWidget, TileSwitch,
    ToolPalette, ToolPalettePanel, UiState, UiStateHandle, get_main_frame,
};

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
        self.save_storage(storage);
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
