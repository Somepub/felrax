mod components;
mod overlay;
mod storage;
mod symbols;
mod util;

// External
use eframe::CreationContext;

use egui_toast::Toasts;
use galileo::Map;
use galileo::error::GalileoError;
use log::{debug, error};
use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use thiserror::Error;

// Internal
use felrax_core::device::Device;
use felrax_core::gps::GpsLocation;
use felrax_core::plugin::bus::PluginBus;
use felrax_core::plugin::discover::PluginDiscovery;

use eframe::egui::{Align2, CentralPanel, Direction, Ui};
use galileo_egui::{EguiMap, EguiMapState};

use crate::components::smart_sidebar::SmartSidebarWidget;
use crate::components::{
    CameraFeedPanel, Chat, DrawingIndicator, FeatureActionPopup, FeatureSelectionPopup,
    GroupsPanel, GroupsSidebar, Info, MarkerIndicator, MarkerSelectionPopup, MenuIcons, Plugins,
    ScaleBar, SettingsPopup, TileSwitch, Toast, UiState, UiStateHandle, get_main_frame,
};
pub use crate::overlay::SelfPlacedHandle;
pub use crate::overlay::drawing::{DrawingInProgressHandle, DrawingMode, create_draw_handler};
pub use crate::overlay::marker::create_marker_handler;
pub use crate::overlay::milgraphic::create_graphic_handler;
pub use crate::overlay::pli::BubbleClickHandler;
pub use crate::overlay::selection::create_selection_handler;

use crate::overlay::{Overlay, OverlayHandle, pli::handle_map_click};
use crate::storage::AppStorage;
use crate::util::{
    plugin::PluginFeatureIndex,
    polling,
    tile_layer::{BaseTile, switch_base_layer},
};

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
    storage: AppStorage,
    menu_state: UiStateHandle,
    overlay_state: OverlayHandle,
    gps_rx: Receiver<GpsLocation>,
    current_gps: Option<RwLock<GpsLocation>>,
    tile_cache_dir: std::path::PathBuf,
    base_tile: BaseTile,
    plugin_bus: Option<Arc<PluginBus>>,
    plugin_index: PluginFeatureIndex,
    self_placed_index: crate::overlay::SelfPlacedHandle,
    device: Device,
    chat: Chat,
    camera_feed: CameraFeedPanel,
}

const STORAGE_KEY: &str = "FELRAX";

impl FelraxUi {
    pub fn create_initial_map_with_layers(map: Map) -> (Map, OverlayHandle, UiStateHandle) {
        let overlay_state = Arc::new(RwLock::new(Overlay::new()));
        let menu_state: UiStateHandle = Arc::new(RwLock::new(UiState::new()));

        (map, overlay_state, menu_state)
    }

    pub fn new(
        mut map_state: EguiMapState,
        cc: &CreationContext<'_>,
        gps_rx: Receiver<GpsLocation>,
        tile_cache_dir: std::path::PathBuf,
        overlay_state: OverlayHandle,
        menu_state: UiStateHandle,
        device: Device,
        plugin_bus: Option<Arc<PluginBus>>,
        self_placed_index: crate::overlay::SelfPlacedHandle,
    ) -> Self {
        let plugin_index = PluginFeatureIndex::default();

        egui_extras::install_image_loaders(&cc.egui_ctx);

        let base_tile = BaseTile::Osm;

        let mut overlay = overlay_state.write();
        overlay.init_self_marker_layer(map_state.map_mut());
        overlay.init_pli_layer(map_state.map_mut());
        drop(overlay);

        let mut storage: AppStorage = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();

        let device = storage.load_device(device);

        let plugins = PluginDiscovery::discover_plugins();
        for p in &plugins {
            if storage.is_plugin_enabled(&p.id) {
                PluginDiscovery::start_plugin(p);
            }
        }

        {
            let overlay = overlay_state.read();
            let mut chat_state = overlay.chat.write();
            chat_state.chats = storage.chat_history.clone();
            chat_state.seen_uids = storage.chat_seen_uids.clone();
        }

        let chat = Chat::new(overlay_state.clone(), device.clone(), plugin_bus.clone());

        Self {
            map_state,
            storage,
            menu_state,
            overlay_state: overlay_state.clone(),
            gps_rx,
            current_gps: None,
            device,
            tile_cache_dir,
            base_tile,
            plugin_bus,
            plugin_index,
            self_placed_index,
            chat,
            camera_feed: CameraFeedPanel::new(),
        }
    }
}

impl eframe::App for FelraxUi {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let chat = self.overlay_state.read().chat.read().clone();
        self.storage.chat_history = chat.chats.clone();
        self.storage.chat_seen_uids = chat.seen_uids.clone();
        eframe::set_value(storage, STORAGE_KEY, &self.storage);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        let overlay_state = &self.overlay_state;
        let plugin_bus = &self.plugin_bus;
        let map_state = &mut self.map_state;
        let plugin_index = &mut self.plugin_index;
        let device = &self.device;
        let storage = &mut self.storage;
        let gps_rx = &self.gps_rx;
        let current_gps = &mut self.current_gps;
        polling::poll_and_schedule(
            &ctx,
            overlay_state,
            plugin_bus.as_deref(),
            map_state,
            plugin_index,
            device,
            &mut storage.deleted_feature_uids,
            gps_rx,
            current_gps,
            &mut self.camera_feed,
        );

        let (
            draw_meta,
            drawing_in_progress,
            marker_meta,
            selection_items,
            layer_manager,
            graphic_meta,
        ) = {
            let overlay = self.overlay_state.read();
            (
                overlay.draw_meta.clone(),
                overlay.drawing_in_progress.clone(),
                overlay.marker_meta.clone(),
                overlay.selection_items.clone(),
                overlay.layer_manager.clone(),
                overlay.graphic_meta.clone(),
            )
        };

        let mut toasts = Toasts::new()
            .anchor(Align2::RIGHT_BOTTOM, (-10.0, -10.0))
            .direction(Direction::BottomUp);

        CentralPanel::default()
            .frame(get_main_frame())
            .show_inside(ui, |ui| {
                EguiMap::new(&mut self.map_state).show_ui(ui);

                handle_map_click(ui, &self.overlay_state, self.map_state.map_mut());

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
                            Toast::error(&e.to_string());
                        }
                    },
                }
                .show(ui);

                FeatureActionPopup::new(
                    self.menu_state.clone(),
                    selection_items.clone(),
                    layer_manager.clone(),
                )
                .show(
                    ui,
                    self.map_state.map_mut(),
                    &mut self.plugin_index,
                    &mut self.storage.deleted_feature_uids,
                    &self.self_placed_index,
                    self.plugin_bus.as_ref(),
                    &self.device.uid,
                );

                ScaleBar::show(ui, self.map_state.map());

                Info::new(self.current_gps.as_ref(), self.device.clone()).show(ui);

                SettingsPopup::new(self.menu_state.clone()).show(ui, &mut self.device);

                GroupsPanel::new(self.menu_state.clone()).show(ui, &mut self.device);

                self.chat.show(ui, self.map_state.map_mut());

                {
                    let show = self.menu_state.read().show_camera_feed;
                    let mut sending = self.menu_state.read().camera_sending;
                    let mut mode = self.menu_state.read().stream_mode;
                    self.camera_feed.show(
                        ui,
                        show,
                        &mut sending,
                        &mut mode,
                        &self.device.uid.clone(),
                        self.plugin_bus.as_deref(),
                    );
                    self.camera_feed.receive.tick_removals();
                    let mut state = self.menu_state.write();
                    state.camera_sending = sending;
                    state.stream_mode = mode;
                }

                SmartSidebarWidget::show(
                    ui,
                    &marker_meta,
                    &layer_manager,
                    self.map_state.map_mut(),
                    self.plugin_bus.as_deref(),
                    &self.device.uid,
                    Some(&self.self_placed_index),
                );

                GroupsSidebar::show(ui, &mut self.device);

                toasts.show(ui);
            });
    }
}
