use wasm_bindgen::prelude::*;

use galileo::MapBuilder;
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;

use crate::map::layer::LayerManager;
use crate::map::pli_symbol::SimplePliSymbol;
use crate::sdk::wasm::bus::WasmBus;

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
    galileo_egui::InitBuilder::new(map).init().expect("map");
}
