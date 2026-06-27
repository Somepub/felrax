use std::sync::Arc;
use wasm_bindgen::prelude::*;

use galileo::MapBuilder;
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;

use crate::map::layer::LayerManager;
use crate::map::pli_symbol::SimplePliSymbol;
use crate::sdk::wasm::bus::WasmBus;

struct WasmMapApp {
    map: galileo_egui::EguiMapState,
    map_requires_redraw: Arc<std::sync::atomic::AtomicBool>,
}

impl eframe::App for WasmMapApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Check if WasmBus requested a redraw and forward it to the map
        if self
            .map_requires_redraw
            .load(std::sync::atomic::Ordering::Acquire)
        {
            self.map.request_redraw();
            self.map_requires_redraw
                .store(false, std::sync::atomic::Ordering::Release);
        }

        egui::CentralPanel::default().show_inside(ui, |ui| {
            self.map.render(ui);
        });
    }
}

#[wasm_bindgen]
pub fn start_map(bus: &WasmBus) {
    let tile = RasterTileLayerBuilder::new_osm().build().expect("tile");
    let manager: LayerManager<SimplePliSymbol> = LayerManager::new();

    let mut map = MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(tile)
        .build();

    bus.attach_to_map(&mut map, &manager);
    let egui_ctx_arc = bus.egui_ctx_arc();
    let map_requires_redraw = bus.map_requires_redraw();
    galileo_egui::InitBuilder::new(map)
        .with_app_builder(move |egui_map_state, cc| {
            *egui_ctx_arc.write() = Some(cc.egui_ctx.clone());
            Box::new(WasmMapApp {
                map: egui_map_state,
                map_requires_redraw,
            })
        })
        .init()
        .expect("map");
}
