#![cfg(target_os = "android")]
use android_activity::AndroidApp;

use egui_wgpu::WgpuSetup;
use felrax_core::gps::{GpsLocation, GpsManager};
use felrax_ui::{create_click_handler, FelraxUi, SelfMarker};
use galileo::Map;
use galileo::{
    control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder, MapBuilder,
};
use galileo_egui::InitBuilder;
use log::info;
use log::LevelFilter;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wgpu::Backends;

#[no_mangle]
pub fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(LevelFilter::Info));

    let (gps_tx, gps_rx) = mpsc::channel::<GpsLocation>();
    let marker = Arc::new(parking_lot::RwLock::new(SelfMarker::new()));
    let data_dir = app.internal_data_path().unwrap();

    let tile_cache_dir = data_dir.join("tile_cache");
    std::fs::create_dir_all(&tile_cache_dir).expect("Failed to create tile cache dir");

    let mut raster_layer = RasterTileLayerBuilder::new_osm()
        .with_file_cache_checked(&tile_cache_dir.clone())
        .build()
        .expect("failed to create layer");
    // perf: prevent lag when panning
    raster_layer.set_fade_in_duration(web_time::Duration::ZERO);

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

    let persistence_file = data_dir.join("felrax.ron");
    let mut native_options = eframe::NativeOptions::default();
    native_options.android_app = Some(app.clone());
    native_options.persist_window = true;
    native_options.persistence_path = Some(persistence_file.into());
    match &mut native_options.wgpu_options.wgpu_setup {
        WgpuSetup::CreateNew(create_new) => {
            // Vulkan crashes - I have wasted many weeks and read countless tombstones - no fucking clue why it dosent work
            // Make sure to force GL otherwise it will crash
            create_new.instance_descriptor.backends = Backends::GL;
        }
        WgpuSetup::Existing(_) => {}
    }

    let gps_manager = GpsManager::new();
    gps_manager.set_location_callback(move |location: GpsLocation| {
        let _ = gps_tx.send(location);
    });
    gps_manager
        .start_location_updates(&app)
        .expect("Failed to start GPS");

    InitBuilder::new(map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_handlers([Box::new(handler) as Box<dyn UserEventHandler>])
        .with_app_builder(move |mut map_state, cc| {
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
                tile_cache_dir.clone(),
            ))
        })
        .init()
        .expect("Couldn't create Android window");
}
