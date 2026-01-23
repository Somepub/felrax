use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
};

use eframe::WindowBuilderHook;

use felrax_core::gps::{GpsLocation, GpsManager};
use felrax_ui::{FelraxUi, SelfMarker, create_click_handler};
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

    let init_map = MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(raster_layer)
        .build();

    let (
        map,
        drawing_mode,
        draw_color,
        draw_size,
        current_layer,
        drawing_in_progress,
        drawing_fill,
        temp_marker_layer,
        text_layer,
        pending_text_label,
    ) = FelraxUi::create_initial_map_with_layers(init_map);
    let (gps_tx, gps_rx) = mpsc::channel::<GpsLocation>();
    let marker = Arc::new(parking_lot::RwLock::new(SelfMarker::new()));

    let handler = create_click_handler(
        drawing_mode.clone(),
        draw_color.clone(),
        draw_size.clone(),
        current_layer.clone(),
        drawing_in_progress.clone(),
        drawing_fill.clone(),
        temp_marker_layer.clone(),
        text_layer.clone(),
        pending_text_label.clone(),
    );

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
        .with_handlers([Box::new(handler) as Box<dyn UserEventHandler>])
        .with_app_builder(move |map_state, cc| {
            Box::new(FelraxUi::new_with_layers(
                map_state,
                cc,
                drawing_mode.clone(),
                draw_color.clone(),
                draw_size.clone(),
                drawing_fill.clone(),
                drawing_in_progress.clone(),
                pending_text_label.clone(),
                current_layer.clone(),
                gps_rx,
                marker.clone(),
                cache_path.clone(),
            ))
        })
        .init()
        .expect("Couldn't create desktop window");
}
