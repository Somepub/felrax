mod arrow_point;
mod components;
mod drawing;
mod pli_manager;

pub use drawing::{
    CurrentLayers, CurrentLayersState, DrawingInProgressState, DrawingMode, create_click_handler,
};

use felrax_core::gps::GpsLocation;
pub use pli_manager::PliManager;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use components::{DrawingIndicator, FeatureSelectionPopup, MenuIcons};
use eframe::egui;
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;
use galileo::{Map, MapBuilder};
use galileo_egui::{EguiMap, EguiMapState};
use parking_lot::RwLock;

use std::sync::Arc;

use crate::drawing::{DrawColorState, DrawSizeState, DrawingModeState};

#[derive(serde::Deserialize, serde::Serialize)]
struct AppStorage {}

impl Default for AppStorage {
    fn default() -> Self {
        Self {}
    }
}

pub struct FelraxUi {
    map_state: EguiMapState,
    storage: AppStorage,
    drawing_mode: DrawingModeState,
    show_overlay: bool,
    draw_color: DrawColorState,
    draw_size: DrawSizeState,
    _current_layers: CurrentLayersState,
    gps_rx: Receiver<GpsLocation>,
    pli_manager: Arc<RwLock<PliManager>>,
    last_resolution: Option<f64>,
}

const STORAGE_KEY: &str = "FELRAX";

impl FelraxUi {
    pub fn create_initial_map_with_layers() -> (
        Map,
        DrawingModeState,
        DrawColorState,
        DrawSizeState,
        CurrentLayersState,
        DrawingInProgressState,
    ) {
        let drawing_mode: DrawingModeState = Arc::new(RwLock::new(DrawingMode::None));
        let draw_color: DrawColorState = Arc::new(RwLock::new(egui::Color32::WHITE));
        let draw_size: DrawSizeState = Arc::new(RwLock::new(8.0));
        let current_layers: CurrentLayersState = Arc::new(RwLock::new(CurrentLayers::default()));
        let drawing_in_progress: DrawingInProgressState = Arc::new(RwLock::new(Default::default()));

        let raster_layer = RasterTileLayerBuilder::new_osm()
            .build()
            .expect("failed to create layer");

        let map = MapBuilder::default()
            .with_latlon(59.437, 24.7536)
            .with_z_level(8)
            .with_layer(raster_layer)
            .build();

        (
            map,
            drawing_mode,
            draw_color,
            draw_size,
            current_layers,
            drawing_in_progress,
        )
    }

    pub fn new_with_layers(
        mut map_state: EguiMapState,
        cc: &eframe::CreationContext<'_>,
        drawing_mode: DrawingModeState,
        draw_color: DrawColorState,
        draw_size: DrawSizeState,
        current_layers: CurrentLayersState,
        gps_rx: Receiver<GpsLocation>,
        pli_manager: Arc<RwLock<PliManager>>,
    ) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);

        #[cfg(target_os = "android")]
        {
            let mut pli = pli_manager.write();
            pli.init_layer(map_state.map_mut());
        }

        let storage: AppStorage = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();

        Self {
            map_state,
            storage,
            drawing_mode,
            show_overlay: false,
            draw_color,
            draw_size,
            _current_layers: current_layers,
            gps_rx,
            pli_manager,
            last_resolution: None,
        }
    }
}

impl eframe::App for FelraxUi {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, STORAGE_KEY, &self.storage);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(100));
        {
            let mut updated = false;

            while let Ok(loc) = self.gps_rx.try_recv() {
                //info!("Received GPS location: {:?}", loc);
                let mut pli = self.pli_manager.write();
                pli.update_my_position(loc.latitude, loc.longitude, loc.heading_deg.unwrap_or(0.0));
                updated = true;
            }

            if updated {
                self.map_state.request_redraw();
            }
        }

        {
            let resolution = self.map_state.map().view().resolution();
            let zoom_changed = self
                .last_resolution
                .map(|r| (r - resolution).abs() > 0.01)
                .unwrap_or(true);

            if zoom_changed {
                self.last_resolution = Some(resolution);
                self.pli_manager.write().invalidate();
            }
        }

        #[cfg(target_os = "android")]
        let margin = egui::Margin {
            top: 32,
            bottom: 48,
            left: 0,
            right: 0,
        };

        let frame = {
            // Avoid edge-to-edge in Android
            #[cfg(target_os = "android")]
            {
                egui::Frame::NONE.inner_margin(margin)
            }

            #[cfg(not(target_os = "android"))]
            {
                egui::Frame::NONE
            }
        };

        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            EguiMap::new(&mut self.map_state).show_ui(ui);

            MenuIcons::new(&mut self.show_overlay).show(ui);

            DrawingIndicator::new(&self.drawing_mode, &self.draw_color, &self.draw_size).show(ui);

            FeatureSelectionPopup::new(
                &mut self.show_overlay,
                &self.drawing_mode,
                &self.draw_color,
                &self.draw_size,
            )
            .show(ui);
        });
    }
}
