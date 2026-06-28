use std::sync::Arc;
use wasm_bindgen::prelude::*;

use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;
use galileo::MapBuilder;

use crate::map::layer::LayerManager;
use crate::map::pli_symbol::SimplePliSymbol;
use crate::sdk::wasm::bus::WasmBus;

#[wasm_bindgen]
pub fn start_map() {
    let tile = RasterTileLayerBuilder::new_osm().build().expect("tile");

    let mut map = MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(tile)
        .build();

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
