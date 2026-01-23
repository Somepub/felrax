mod components;
mod overlay;
mod storage;
mod symbols;
mod util;

use felrax_core::device::Device;
// Not sure if "overlay" is best module to use here / or move it to core
pub use overlay::drawing::{
    CurrentLayers, CurrentLayersState, DrawColorState, DrawFillState, DrawSizeState,
    DrawingInProgressState, DrawingMode, DrawingModeState, create_click_handler,
};

use felrax_core::gps::GpsLocation;
pub use overlay::SelfMarker;

use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use components::{DrawingIndicator, FeatureSelectionPopup, Info, MenuIcons};
use eframe::egui::{CentralPanel, Color32, Context, Frame, Margin};
use galileo::Map;
use galileo_egui::{EguiMap, EguiMapState};

use crate::{
    components::TileSwitch,
    overlay::drawing::{TempMarkerLayerState, TextLayerState},
    storage::AppStorage,
    symbols::text::PendingTextLabelState,
    util::tile_layer::{BaseTile, switch_base_layer},
};

// TODO:: make seperate struct for drawing, menu, etc
pub struct FelraxUi {
    map_state: EguiMapState,
    storage: AppStorage,
    drawing_mode: DrawingModeState,
    show_menu_overlay: bool,
    show_tiles_overlay: bool,
    draw_color: DrawColorState,
    draw_size: DrawSizeState,
    drawing_fill: DrawFillState,
    drawing_in_progress: DrawingInProgressState,
    pending_text_label: PendingTextLabelState,
    _current_layers: CurrentLayersState,
    gps_rx: Receiver<GpsLocation>,
    self_marker: Arc<RwLock<SelfMarker>>,
    current_gps: Option<RwLock<GpsLocation>>,
    device: Device,
    tile_cache_dir: std::path::PathBuf,
    base_tile: BaseTile,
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
        DrawFillState,
        TempMarkerLayerState,
        TextLayerState,
        PendingTextLabelState,
    ) {
        let drawing_mode: DrawingModeState = Arc::new(RwLock::new(DrawingMode::None));
        let draw_color: DrawColorState = Arc::new(RwLock::new(Color32::WHITE));
        let draw_size: DrawSizeState = Arc::new(RwLock::new(8.0));

        let current_layers: CurrentLayersState = Arc::new(RwLock::new(CurrentLayers::default()));
        let drawing_in_progress: DrawingInProgressState = Arc::new(RwLock::new(Default::default()));
        let drawing_fill: DrawFillState = Arc::new(RwLock::new(Default::default()));
        let temp_marker_layer: TempMarkerLayerState = Arc::new(RwLock::new(Default::default()));
        let text_layer: TextLayerState = Arc::new(RwLock::new(Default::default()));
        let pending_text_label: PendingTextLabelState = Arc::new(RwLock::new(Default::default()));

        (
            map,
            drawing_mode,
            draw_color,
            draw_size,
            current_layers,
            drawing_in_progress,
            drawing_fill,
            temp_marker_layer,
            text_layer,
            pending_text_label,
        )
    }

    pub fn new_with_layers(
        mut map_state: EguiMapState,
        cc: &eframe::CreationContext<'_>,
        drawing_mode: DrawingModeState,
        draw_color: DrawColorState,
        draw_size: DrawSizeState,
        drawing_fill: DrawFillState,
        drawing_in_progress: DrawingInProgressState,
        pending_text_label: PendingTextLabelState,
        current_layers: CurrentLayersState,
        gps_rx: Receiver<GpsLocation>,
        self_marker: Arc<RwLock<SelfMarker>>,
        tile_cache_dir: std::path::PathBuf,
    ) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);

        let base_tile = BaseTile::Osm;

        let mut marker = self_marker.write();
        marker.init_layer(map_state.map_mut());

        let mut storage: AppStorage = cc
            .storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();

        let device = storage.load_or_create_device();

        // This "renders" device to UI
        // TODO:: find a better way
        cc.egui_ctx
            .request_repaint_after(std::time::Duration::from_millis(100));

        Self {
            map_state,
            storage,
            drawing_mode,
            show_menu_overlay: false,
            show_tiles_overlay: false,
            draw_color,
            draw_size,
            drawing_fill,
            drawing_in_progress,
            pending_text_label,
            _current_layers: current_layers,
            gps_rx,
            self_marker: self_marker.clone(),
            current_gps: None,
            device,
            tile_cache_dir,
            base_tile,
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

            MenuIcons::new(&mut self.show_menu_overlay, &mut self.show_tiles_overlay).show(ui);

            DrawingIndicator::new(
                &self.drawing_mode,
                &self.draw_color,
                &self.draw_size,
                &self.drawing_fill,
                &self.drawing_in_progress,
                &self.pending_text_label,
            )
            .show(ui);

            FeatureSelectionPopup::new(&mut self.show_menu_overlay, &self.drawing_mode).show(ui);

            if let Some(gps) = self.current_gps.as_ref() {
                Info::new(&gps.read(), self.device.clone()).show(ui);
            }

            TileSwitch {
                show_tiles_overlay: &mut self.show_tiles_overlay,
                current: &mut self.base_tile,
                on_change: &mut |tile| {
                    switch_base_layer(&mut self.map_state, tile, Some(&self.tile_cache_dir));
                },
            }
            .show(ui);
        });
    }
}
