mod components;
mod storage;
pub mod util;

use crate::components::smart_sidebar::SmartSidebarWidget;
use crate::components::{
    CameraFeedPanel, Chat, DrawingIndicator, FeatureActionPopup, FeatureSelectionPopup,
    GroupsPanel, GroupsSidebar, MarkerIndicator, MarkerSelectionPopup, MenuIcons, Plugins,
    ScaleBar, SettingsPopup, UiState, UiStateHandle, get_main_frame,
};
use crate::storage::AppStorage;
use crate::util::{polling, tile_layer::BaseTile};
use eframe::CreationContext;
use eframe::egui::{CentralPanel, Ui};
use felrax_core::dispatcher::{Dispatcher, DispatcherHandle};
use felrax_core::map::state::MapStateHandle;
use felrax_core::platform::PlatformContextHandle;
use felrax_core::platform::extensions::ExtensionManager;
use felrax_core::profile::ProfileHandle;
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
    dispatcher: Dispatcher,
    storage: AppStorage,
    menu_state: UiStateHandle,
    tile_cache_dir: std::path::PathBuf,
    base_tile: BaseTile,
    chat: Chat,
    camera_feed: CameraFeedPanel,
}

const STORAGE_KEY: &str = "FELRAX";

impl FelraxUi {
    pub fn create_initial_map_with_layers(map: Map) -> (Map, UiStateHandle) {
        let menu_state: UiStateHandle = Arc::new(RwLock::new(UiState::new()));

        (map, menu_state)
    }

    pub fn new(
        map_state: EguiMapState,
        dispatcher: Dispatcher,
        cc: &CreationContext<'_>,
        tile_cache_dir: std::path::PathBuf,
        menu_state: UiStateHandle,
    ) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);

        let base_tile = BaseTile::Osm;

        let storage: AppStorage = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();

        let plugins = ExtensionManager::discover();
        for p in &plugins {
            if storage.is_plugin_enabled(&p.id) {
                ExtensionManager::start(p);
            }
        }

        let chat = Chat::new();

        Self {
            map_state,
            dispatcher,
            storage,
            menu_state,
            tile_cache_dir,
            base_tile,
            chat,
            camera_feed: CameraFeedPanel::new(),
        }
    }
}

impl eframe::App for FelraxUi {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, STORAGE_KEY, &self.storage);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        match self.dispatcher.process_queued(self.map_state.map_mut()) {
            Ok(result) => {
                if result.map_changed {
                    self.map_state.request_redraw();
                }

                if result.ui_changed {
                    ctx.request_repaint();
                }
            }

            Err(err) => {
                error!("Failed to process events: {}", err);
            }
        }

        polling::poll_and_schedule(&ctx, &mut self.camera_feed);

        let state = self.dispatcher.map_state().read();

        let draw_meta = state.draw_meta.clone();

        let marker_meta = state.marker_meta.clone();

        let graphic_meta = state.graphic_meta.clone();

        drop(state);

        CentralPanel::default()
            .frame(get_main_frame())
            .show_inside(ui, |ui| {
                EguiMap::new(&mut self.map_state).show_ui(ui);

                MenuIcons::new(
                    self.menu_state.clone(),
                    self.camera_feed.receive.streams.len(),
                )
                .show(ui);

                DrawingIndicator::new(
                    draw_meta.clone(),
                    drawing_in_progress.clone(),
                    graphic_meta.clone(),
                )
                .show(ui);

                FeatureSelectionPopup::new(
                    self.menu_state.clone(),
                    draw_meta.clone(),
                    graphic_meta.clone(),
                )
                .show(ui);

                MarkerIndicator::new(marker_meta.clone()).show(ui);

                MarkerSelectionPopup::new(self.menu_state.clone(), marker_meta.clone()).show(ui);

                Plugins::new(self.menu_state.clone()).show(ui, &mut self.storage);

                FeatureActionPopup::new(
                    self.menu_state.clone(),
                    selection_items.clone(),
                    layer_manager.clone(),
                )
                .show(
                    ui,
                    self.map_state.map_mut(),
                    &self.self_placed_index,
                    &self.device.uid,
                );

                ScaleBar::show(ui, self.map_state.map());

                SettingsPopup::new(self.menu_state.clone()).show(ui, &mut self.device);

                GroupsPanel::new(self.menu_state.clone()).show(ui, &mut self.device);

                self.chat.show(ui, self.map_state.map_mut());

                {
                    let show = self.menu_state.read().show_camera_feed;

                    let mut sending = self.menu_state.read().camera_sending;

                    let mut mode = self.menu_state.read().stream_mode;

                    self.camera_feed
                        .show(ui, show, &mut sending, &mut mode, &self.device.uid);

                    let mut state = self.menu_state.write();

                    state.camera_sending = sending;

                    state.stream_mode = mode;
                }

                SmartSidebarWidget::show(
                    ui,
                    &marker_meta,
                    &layer_manager,
                    self.map_state.map_mut(),
                    &self.device.uid,
                    Some(&self.self_placed_index),
                );

                GroupsSidebar::show(ui, &mut self.device);
            });
    }
}
