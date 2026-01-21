mod components;
mod overlay;
mod storage;
mod symbols;

use felrax_core::device::Device;
// Not sure if "overlay" is best module to use here / or move it to core
pub use overlay::drawing::{
    CurrentLayers, CurrentLayersState, DrawColorState, DrawSizeState, DrawingInProgressState,
    DrawingMode, DrawingModeState, create_click_handler,
};

use felrax_core::gps::GpsLocation;
pub use overlay::SelfMarker;

use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use components::{DrawingIndicator, FeatureSelectionPopup, Info, MenuIcons};
use eframe::egui::{CentralPanel, Color32, Context, Frame, Margin};
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;
use galileo::{Map, MapBuilder};
use galileo_egui::{EguiMap, EguiMapState};

use crate::storage::AppStorage;

pub struct FelraxUi {
    map_state: EguiMapState,
    storage: AppStorage,
    drawing_mode: DrawingModeState,
    show_overlay: bool,
    draw_color: DrawColorState,
    draw_size: DrawSizeState,
    _current_layers: CurrentLayersState,
    gps_rx: Receiver<GpsLocation>,
    self_marker: Arc<RwLock<SelfMarker>>,
    current_gps: Option<RwLock<GpsLocation>>,
    device: Device,
}

const STORAGE_KEY: &str = "FELRAX";

impl FelraxUi {
    pub fn create_initial_map_with_layers(
        map: Map,
    ) -> (
        Map,
        DrawingModeState,
        DrawColorState,
        DrawSizeState,
        CurrentLayersState,
        DrawingInProgressState,
    ) {
        // Todo:: Move this to seperate file?
        let drawing_mode: DrawingModeState = Arc::new(RwLock::new(DrawingMode::None));
        let draw_color: DrawColorState = Arc::new(RwLock::new(Color32::WHITE));
        let draw_size: DrawSizeState = Arc::new(RwLock::new(8.0));

        let current_layers: CurrentLayersState = Arc::new(RwLock::new(CurrentLayers::default()));
        let drawing_in_progress: DrawingInProgressState = Arc::new(RwLock::new(Default::default()));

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
        self_marker: Arc<RwLock<SelfMarker>>,
    ) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);

        let mut marker = self_marker.write();
        marker.init_layer(map_state.map_mut());

        let mut storage: AppStorage = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();

        let device = storage.load_or_create_device();

        // TODO:: find a better way
        cc.egui_ctx
            .request_repaint_after(std::time::Duration::from_millis(100));

        Self {
            map_state,
            storage,
            drawing_mode,
            show_overlay: false,
            draw_color,
            draw_size,
            _current_layers: current_layers,
            gps_rx,
            self_marker: self_marker.clone(),
            current_gps: None,
            device,
        }
    }
}

impl eframe::App for FelraxUi {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        // Todo:: Implement saving functionality for resolution, etc
        eframe::set_value(storage, STORAGE_KEY, &self.storage);
    }

    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // There is probably a better way to do this, but it works for now.
        // This is needed so marker renders without panning the map.
        ctx.request_repaint_after(Duration::from_millis(500));

        {
            while let Ok(loc) = self.gps_rx.try_recv() {
                //info!("UI Received GPS location: {:?}", loc);
                let mut marker = self.self_marker.write();
                marker.update_my_position(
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

            self.self_marker.write().set_outline_enabled(outline_on);

            if outline_on {
                self.map_state.request_redraw();
            }
        }

        // TODO:: This should come from android;
        #[cfg(target_os = "android")]
        let margin = Margin {
            top: 32,
            bottom: 48,
            left: 0,
            right: 0,
        };

        let frame = {
            // Avoid edge-to-edge in Android
            #[cfg(target_os = "android")]
            {
                Frame::NONE.inner_margin(margin)
            }

            #[cfg(not(target_os = "android"))]
            {
                Frame::NONE
            }
        };

        CentralPanel::default().frame(frame).show(ctx, |ui| {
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

            if let Some(gps) = self.current_gps.as_ref() {
                Info::new(&gps.read(), self.device.clone()).show(ui);
            }
        });
    }
}
