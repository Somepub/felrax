mod components;
mod storage;
pub mod util;

use crate::components::smart_sidebar::SmartSidebarWidget;
use crate::components::{Info, TileSwitch};

pub use crate::components::{
    CameraFeedPanel, Chat, GroupsPanel, GroupsSidebar, MenuIcons, Plugins, ScaleBar, SettingsPanel,
    ToolPalette, UiState, UiStateHandle, get_main_frame,
};

use crate::storage::AppStorage;
use crate::util::tile_layer::switch_base_layer;
use crate::util::{polling, tile_layer::BaseTile};

use eframe::CreationContext;
use eframe::egui::{CentralPanel, Ui};

use felrax_core::platform::extensions::ExtensionManager;
use felrax_core::runtime::RuntimeHandle;

use galileo::Map;
use galileo::error::GalileoError;
use galileo_egui::{EguiMap, EguiMapState};

use log::{debug, error};
use parking_lot::RwLock;
use std::sync::Arc;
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

pub struct FelraxUi {
    map_state: EguiMapState,
    runtime: RuntimeHandle,
    storage: AppStorage,
    menu_state: UiStateHandle,
    tile_cache_dir: std::path::PathBuf,
    base_tile: BaseTile,
    chat: Chat,
    camera_feed: CameraFeedPanel,
    groups_sidebar: GroupsSidebar,
}

const STORAGE_KEY: &str = "FELRAX";

impl FelraxUi {
    pub fn create_initial_map_with_layers(map: Map) -> (Map, UiStateHandle) {
        let menu_state: UiStateHandle = Arc::new(RwLock::new(UiState::new()));
        (map, menu_state)
    }

    pub fn new(
        map_state: EguiMapState,
        runtime: RuntimeHandle,
        cc: &CreationContext<'_>,
        tile_cache_dir: std::path::PathBuf,
        menu_state: UiStateHandle,
    ) -> Self {
        log::info!("Starting Felrax UI");

        egui_extras::install_image_loaders(&cc.egui_ctx);

        let base_tile = BaseTile::Osm;

        let storage: AppStorage = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();

        let plugins = ExtensionManager::discover();
        for plugin in &plugins {
            if storage.is_plugin_enabled(&plugin.id) {
                ExtensionManager::start(plugin);
            }
        }

        let dispatcher_handle = runtime.dispatcher();
        let core_map_state = runtime.map_state();
        let platform = runtime.context();

        let chat = Chat::new(core_map_state.clone(), dispatcher_handle.clone());

        let camera_feed =
            CameraFeedPanel::new(dispatcher_handle.clone(), platform.profile_store.clone());

        let groups_sidebar = GroupsSidebar::new(platform.profile_store.clone());

        log::info!("UI initialized");

        Self {
            map_state,
            runtime,
            storage,
            menu_state,
            tile_cache_dir,
            base_tile,
            chat,
            camera_feed,
            groups_sidebar,
        }
    }
}

impl eframe::App for FelraxUi {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, STORAGE_KEY, &self.storage);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        #[cfg(feature = "hotreload")]
        {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                subsecond::call(|| {
                    self.update_inner(ui, _frame);
                });
            }));

            if let Err(err) = result {
                log::error!("hotreload update panic: {:?}", err);
            }
        }

        #[cfg(not(feature = "hotreload"))]
        {
            self.update_inner(ui, _frame);
        }
    }
}

impl FelraxUi {
    fn update_inner(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        polling::poll_and_schedule(&ctx, &mut self.camera_feed);

        let dispatcher_handle = self.runtime.dispatcher();
        let renderer_handle = self.runtime.renderer();
        let state = self.runtime.map_state();
        let profile = self.runtime.profile();
        let platform = self.runtime.context();

        let identity = profile.read().identity.clone();

        let (
            drawing,
            drawing_in_progress,
            marker_meta,
            graphic_meta,
            selected_features,
            current_gps,
        ) = {
            let state = state.read();

            (
                state.draw_meta.clone(),
                state.drawing_in_progress.clone(),
                state.marker_meta.clone(),
                state.graphic_meta.clone(),
                state.selected_features.clone(),
                state.current_gps.clone(),
            )
        };

        CentralPanel::default()
            .frame(get_main_frame())
            .show_inside(ui, |ui| {
                EguiMap::new(&mut self.map_state).show_ui(ui);

                MenuIcons::new(
                    self.menu_state.clone(),
                    self.camera_feed.receive.streams.len(),
                )
                .show(ui);

                Info::new(current_gps, identity).show(ui);

                ToolPalette::new(
                    self.menu_state.clone(),
                    drawing.clone(),
                    graphic_meta.clone(),
                    marker_meta.clone(),
                )
                .show(ui);

                TileSwitch {
                    menu_state: self.menu_state.clone(),
                    current: self.base_tile,
                    on_change: |tile| match switch_base_layer(
                        &mut self.map_state,
                        tile,
                        Some(&self.tile_cache_dir),
                    ) {
                        Ok(tile) => debug!("Base layer switched to {}", tile),
                        Err(e) => {
                            error!("Failed to switch base layer: {}", e);
                            //Toast::error(&e.to_string());
                        }
                    },
                }
                .show(ui);

                Plugins::new(self.menu_state.clone()).show(ui, &mut self.storage);

                {
                    let map = self.map_state.map();
                    ScaleBar::show(ui, &*map);
                }

                SettingsPanel::new(self.menu_state.clone(), platform.profile_store.clone())
                    .show(ui);

                GroupsPanel::new(self.menu_state.clone(), platform.profile_store.clone()).show(ui);

                {
                    let mut map = self.map_state.map_mut();
                    self.chat.show(ui, &mut *map);
                }

                {
                    let show = self.menu_state.read().show_camera_feed;
                    let mut sending = self.menu_state.read().camera_sending;
                    let mut mode = self.menu_state.read().stream_mode;

                    self.camera_feed.show(ui, show, &mut sending, &mut mode);

                    let mut menu = self.menu_state.write();
                    menu.camera_sending = sending;
                    menu.stream_mode = mode;
                }

                {
                    let mut map = self.map_state.map_mut();

                    SmartSidebarWidget::show(
                        ui,
                        &marker_meta,
                        dispatcher_handle.clone(),
                        &mut *map,
                    );
                }

                self.groups_sidebar.show(ui);
            });
    }
}
