
use std::cell::RefCell;
use wasm_bindgen::prelude::*;

use galileo::MapBuilder;
use galileo::layer::raster_tile_layer::RasterTileLayerBuilder;

use crate::map::layer::LayerManager;
use crate::map::pli_symbol::SimplePliSymbol;
use crate::map::self_marker::{SelfMarker, SelfMarkerRef};

thread_local! {
    static SELF_MARKER: RefCell<Option<SelfMarkerRef>> = const { RefCell::new(None) };
}

#[wasm_bindgen]
pub fn start_map() {
    let tile = RasterTileLayerBuilder::new_osm().build().expect("tile");
    let manager: LayerManager<SimplePliSymbol> = LayerManager::new();
    let self_marker: SelfMarkerRef =
        SelfMarkerRef::new(parking_lot::RwLock::new(SelfMarker::new()));

    let mut map = MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(tile)
        .build();

    let size_px = {
        let ppp = map.view().dpi_scale_factor();
        9.0 * ppp
    };
    self_marker.write().init_layer(&mut map, &manager, size_px);
    SELF_MARKER.with(|s| *s.borrow_mut() = Some(self_marker));

    galileo_egui::InitBuilder::new(map).init().expect("map");
}

#[wasm_bindgen]
pub fn update_self_position(lat: f64, lon: f64, heading: f64) {
    SELF_MARKER.with(|s| {
        if let Some(ref marker) = *s.borrow() {
            marker.write().update_my_position(lat, lon, heading);
        }
    });
}
