use std::{path::PathBuf, sync::mpsc};

use felrax_core::{
    device,
    gps::{GpsLocation, GpsManager},
};
use felrax_ui::{FelraxUi, create_draw_handler, create_marker_handler, create_selection_handler};
use galileo::{
    MapBuilder, control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder,
};

fn main() {
    #[cfg(debug_assertions)]
    let cache_path = PathBuf::from(".tile_cache");
    #[cfg(not(debug_assertions))]
    let cache_path = std::env::temp_dir().join("felrax_tile_cache");
    let raster_layer = RasterTileLayerBuilder::new_osm()
        .with_file_cache_checked(cache_path.clone())
        .build()
        .expect("failed to create layer");
    let device = device::Device::new();

    let init_map = MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(raster_layer)
        .build();

    let (map, overlay_state, menu_state) = FelraxUi::create_initial_map_with_layers(init_map);
    let (gps_tx, gps_rx) = mpsc::channel::<GpsLocation>();

    let (draw_meta, marker_meta, drawing_in_progress, layer_manager) = {
        let overlay = overlay_state.read();
        (
            overlay.draw_meta.clone(),
            overlay.marker_meta.clone(),
            overlay.drawing_in_progress.clone(),
            overlay.layer_manager.clone(),
        )
    };

    let draw_handler = create_draw_handler(draw_meta, drawing_in_progress, layer_manager.clone());
    let marker_handler = create_marker_handler(marker_meta, layer_manager.clone());
    let feature_action_handler =
        create_selection_handler(menu_state.clone(), overlay_state.clone());

    let gps_manager = GpsManager::new();
    gps_manager.set_location_callback(move |location: GpsLocation| {
        let _ = gps_tx.send(location);
    });
    gps_manager
        .start_location_updates()
        .expect("Failed to start GPS");

    let mut native_options = eframe::NativeOptions::default();
    // Prevent tiny window when app starts
    native_options.viewport = native_options.viewport.with_inner_size([1200.0, 800.0]);

    galileo_egui::InitBuilder::new(map)
        .with_native_options(native_options)
        .with_handlers([
            Box::new(draw_handler) as Box<dyn UserEventHandler>,
            Box::new(marker_handler) as Box<dyn UserEventHandler>,
            Box::new(feature_action_handler) as Box<dyn UserEventHandler>,
        ])
        .with_app_builder(move |map_state, cc| {
            Box::new(FelraxUi::new(
                map_state,
                cc,
                gps_rx,
                cache_path.clone(),
                overlay_state.clone(),
                menu_state.clone(),
                device,
            ))
        })
        .init()
        .expect("Couldn't create desktop window");
}
