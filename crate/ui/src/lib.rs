mod components;
mod overlay;
mod plugin;
mod storage;
mod symbols;
mod util;

use egui_toast::Toasts;
use felrax_core::device::Device;
use galileo::Map;
use galileo::error::GalileoError;
use log::{debug, error, info};
use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;
use thiserror::Error;

// Not sure if "overlay" is best module to use here
pub use overlay::drawing::{DrawingInProgressHandle, DrawingMode, create_draw_handler};
pub use overlay::marker::create_marker_handler;
pub use overlay::selection::create_selection_handler;
use plugin::apply_plugin_command;

use felrax_core::gps::GpsLocation;
use felrax_core::plugin::bus::PluginBus;

use components::{DrawingIndicator, FeatureSelectionPopup, Info, MenuIcons, Toast};
use eframe::egui::{Align2, CentralPanel, Context, Direction};
use galileo_egui::{EguiMap, EguiMapState};

use crate::components::{FeatureActionPopup, MarkerIndicator, MarkerSelectionPopup, ScaleBar};
use crate::plugin::PluginFeatureIndex;
use crate::{
    components::{TileSwitch, UiState, UiStateHandle, get_main_frame},
    overlay::{Overlay, OverlayState},
    storage::AppStorage,
    util::tile_layer::{BaseTile, switch_base_layer},
};

#[derive(Debug, Error)]
pub enum UiError {
    #[error(transparent)]
    Galileo(#[from] GalileoError),

    #[error("Missing required field: {0}")]
    MissingField(&'static str),

    #[error("Unsupported geometry: {0}")]
    UnsupportedGeom(String),

    #[error("Protobuf conversion error: {0}")]
    ProtoConversion(String),

    #[error("Layer operation failed: {0}")]
    LayerOp(String),
}

pub struct FelraxUi {
    map_state: EguiMapState,
    storage: AppStorage,
    menu_state: UiStateHandle,
    overlay_state: OverlayState,
    gps_rx: Receiver<GpsLocation>,
    current_gps: Option<RwLock<GpsLocation>>,
    tile_cache_dir: std::path::PathBuf,
    base_tile: BaseTile,
    plugin_bus: Arc<PluginBus>,
    plugin_index: PluginFeatureIndex,
    device: Device,
}

const STORAGE_KEY: &str = "FELRAX";

impl FelraxUi {
    pub fn create_initial_map_with_layers(map: Map) -> (Map, OverlayState, UiStateHandle) {
        let overlay_state = Arc::new(RwLock::new(Overlay::new()));
        let menu_state: UiStateHandle = Arc::new(RwLock::new(UiState::new()));

        (map, overlay_state, menu_state)
    }

    pub fn new(
        mut map_state: EguiMapState,
        cc: &eframe::CreationContext<'_>,
        gps_rx: Receiver<GpsLocation>,
        tile_cache_dir: std::path::PathBuf,
        overlay_state: OverlayState,
        menu_state: UiStateHandle,
        device: Device,
        plugin_bus: Arc<PluginBus>,
    ) -> Self {
        let plugin_index = PluginFeatureIndex::default();

        egui_extras::install_image_loaders(&cc.egui_ctx);

        let base_tile = BaseTile::Osm;

        let mut overlay = overlay_state.write();
        overlay.init_self_marker_layer(map_state.map_mut());

        let mut storage: AppStorage = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();

        let device = storage.load_device(device);

        // This "renders" device to UI
        // TODO:: find a better way
        cc.egui_ctx
            .request_repaint_after(std::time::Duration::from_millis(100));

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
        }
    }
}

impl eframe::App for FelraxUi {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        // Todo:: Implement saving functionality for resolution, etc
        eframe::set_value(storage, STORAGE_KEY, &self.storage);
    }

    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        while let Some(env) = self.plugin_bus.try_recv_command() {
            info!("Received plugin command: {:?}", env);
            if let Some(evt) = apply_plugin_command(
                &self.overlay_state.read().layer_manager,
                self.map_state.map_mut(),
                &mut self.plugin_index,
                env,
            ) {
                self.map_state.request_redraw();
                info!("Plugin command processed");
            }
        }

        // There is probably a better way to do this, but it works for now.
        // This is needed so marker renders without panning the map.
        ctx.request_repaint_after(Duration::from_millis(500));

        let overlay = self.overlay_state.read();

        {
            while let Ok(loc) = self.gps_rx.try_recv() {
                //info!("UI Received GPS location: {:?}", loc);
                overlay.self_marker.write().update_my_position(
                    loc.latitude,
                    loc.longitude,
                    loc.heading_deg.unwrap_or(0.0),
                );
                self.current_gps = Some(RwLock::new(loc));
            }
        }

        {
            let res = self.map_state.map().view().resolution();
            let outline_on = res > 0.8;

            overlay.self_marker.write().set_outline_enabled(outline_on);

            if outline_on {
                self.map_state.request_redraw();
            }
        }

        let mut toasts = Toasts::new()
            .anchor(Align2::RIGHT_BOTTOM, (-10.0, -10.0))
            .direction(Direction::BottomUp);

        CentralPanel::default()
            .frame(get_main_frame())
            .show(ctx, |ui| {
                EguiMap::new(&mut self.map_state).show_ui(ui);

                MenuIcons::new(self.menu_state.clone()).show(ui);

                DrawingIndicator::new(
                    overlay.draw_meta.clone(),
                    overlay.drawing_in_progress.clone(),
                )
                .show(ui);

                FeatureSelectionPopup::new(self.menu_state.clone(), overlay.draw_meta.clone())
                    .show(ui);

                MarkerIndicator::new(overlay.marker_meta.clone()).show(ui);

                MarkerSelectionPopup::new(self.menu_state.clone(), overlay.marker_meta.clone())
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
                            Toast::e(e)
                        }
                    },
                }
                .show(ui);

                FeatureActionPopup::new(
                    self.menu_state.clone(),
                    overlay.selection_items.clone(),
                    overlay.layer_manager.clone(),
                )
                .show(ui);

                ScaleBar::show(ui, self.map_state.map());

                if let Some(gps) = self.current_gps.as_ref() {
                    Info::new(&gps.read(), self.device.clone()).show(ui);
                }

                toasts.show(ctx);
            });
    }
}
