use std::{path::PathBuf, sync::mpsc};

use eframe::egui::IconData;
use felrax_core::{
    device::{self, LocationSource},
    gps::{GpsLocation, GpsManager, apply_settings},
    map::{
        SelfPlacedHandle,
        handler::{
            drawing::create_draw_handler, marker::create_marker_handler,
            milgraphic::create_graphic_handler, selection::create_selection_handler,
        },
        pli::BubbleClickHandler,
    },
    plugin::{init_host_bus, ipc::run_host_ipc},
    text::init_text_service,
};
use felrax_egui::FelraxUi;
use galileo::{
    MapBuilder, control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder,
};

fn load_icon() -> IconData {
    let icon_bytes = include_bytes!("../assets/felrax_logo.png");
    let image = image::load_from_memory(icon_bytes)
        .expect("Failed to load icon")
        .to_rgba8();
    let (width, height) = image.dimensions();
    IconData {
        rgba: image.into_raw(),
        width,
        height,
    }
}

fn main() {
    env_logger::builder()
        .filter_module("iroh", log::LevelFilter::Warn)
        .filter_module("iroh_router", log::LevelFilter::Warn)
        .filter_module("tracing", log::LevelFilter::Error)
        .filter_module("noq_udp", log::LevelFilter::Error)
        .filter_level(log::LevelFilter::Info)
        .init();

    #[cfg(debug_assertions)]
    let cache_path = PathBuf::from(".tile_cache");
    #[cfg(not(debug_assertions))]
    let cache_path = std::env::temp_dir().join("felrax_tile_cache");
    let device_path = PathBuf::from("./");
    let _ = init_text_service();
    let device = device::Device::new(device_path);

    {
        let interval_ms = device
            .reporting_rate
            .interval_seconds(device.manual_interval_seconds) as i64
            * 1000;
        let source = match device.location_source {
            LocationSource::Auto => 0,
            LocationSource::GpsOnly => 1,
            LocationSource::NetworkOnly => 2,
        };
        apply_settings(device.location_enabled, interval_ms, source);
    }

    let plugin_bus = init_host_bus(&device);

    let mut raster_layer = RasterTileLayerBuilder::new_osm()
        .with_file_cache_checked(cache_path.clone())
        .build()
        .expect("failed to create layer");
    raster_layer.set_fade_in_duration(web_time::Duration::ZERO);

    let init_map = MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(raster_layer)
        .build();

    let (map, overlay_state, menu_state) = FelraxUi::create_initial_map_with_layers(init_map);
    let (gps_tx, gps_rx) = mpsc::channel::<GpsLocation>();

    let (draw_meta, marker_meta, drawing_in_progress, layer_manager, graphic_meta) = {
        let overlay = overlay_state.read();
        (
            overlay.draw_meta.clone(),
            overlay.marker_meta.clone(),
            overlay.drawing_in_progress.clone(),
            overlay.layer_manager.clone(),
            overlay.graphic_meta.clone(),
        )
    };

    let self_placed: SelfPlacedHandle =
        std::sync::Arc::new(parking_lot::RwLock::new(std::collections::HashMap::new()));

    let draw_handler = create_draw_handler(
        draw_meta,
        drawing_in_progress,
        layer_manager.clone(),
        Some(plugin_bus.clone()),
    );
    let marker_handler = create_marker_handler(
        marker_meta,
        layer_manager.clone(),
        Some(plugin_bus.clone()),
        Some(self_placed.clone()),
    );
    let graphic_handler = create_graphic_handler(graphic_meta, layer_manager.clone());
    let menu_state_clone = menu_state.clone();
    let feature_action_handler = create_selection_handler(
        move || {
            menu_state_clone.write().show_feature_action = true;
        },
        overlay_state.clone(),
    );

    let mut native_options = eframe::NativeOptions::default();
    // Prevent tiny window when app starts
    native_options.viewport = native_options
        .viewport
        .with_inner_size([1200.0, 800.0])
        .with_icon(load_icon());

    galileo_egui::InitBuilder::new(map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_handlers([
            Box::new(draw_handler) as Box<dyn UserEventHandler>,
            Box::new(marker_handler) as Box<dyn UserEventHandler>,
            Box::new(graphic_handler) as Box<dyn UserEventHandler>,
            Box::new(feature_action_handler) as Box<dyn UserEventHandler>,
            Box::new(BubbleClickHandler {
                overlay: overlay_state.clone(),
            }),
        ])
        .with_app_name("Felrax")
        .with_app_builder(move |map_state, cc| {
            let repaint_ctx = cc.egui_ctx.clone();
            let gps_manager = GpsManager::new();

            gps_manager.set_location_callback({
                let repaint_ctx = repaint_ctx.clone();
                move |location: GpsLocation| {
                    let _ = gps_tx.send(location);
                    repaint_ctx.request_repaint();
                }
            });

            gps_manager
                .start_location_updates()
                .expect("Failed to start GPS");

            std::thread::spawn({
                let bus = plugin_bus.clone();
                move || {
                    if let Err(e) = run_host_ipc(bus) {
                        eprintln!("host ipc failed: {e}");
                    }
                }
            });

            plugin_bus.set_wake_hook({
                let ctx = cc.egui_ctx.clone();
                move || ctx.request_repaint()
            });

            Box::new(FelraxUi::new(
                map_state,
                cc,
                gps_rx,
                cache_path.clone(),
                overlay_state.clone(),
                menu_state.clone(),
                device.clone(),
                Some(plugin_bus.clone()),
                self_placed.clone(),
            ))
        })
        .init()
        .expect("Couldn't create desktop window");
}
