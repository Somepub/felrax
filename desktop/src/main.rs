use eframe::egui::IconData;
use felrax_core::{
    map::{SelfPlacedHandle, create_default_handlers},
    platform::{PlatformConfig, init_platform},
    text::init_text_service,
};
use felrax_egui::FelraxUi;
use galileo::{
    MapBuilder, control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder,
};
use std::path::PathBuf;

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
    env_logger::init();

    let _ = init_text_service();

    #[cfg(debug_assertions)]
    let cache_path = PathBuf::from(".tile_cache");

    #[cfg(not(debug_assertions))]
    let cache_path = std::env::temp_dir().join("felrax_tile_cache");

    let profile_dir = PathBuf::from("./");

    let platform = init_platform(
        profile_dir,
        PlatformConfig {
            gps: true,
            ipc: true,
        },
    );

    let mut raster_layer = RasterTileLayerBuilder::new_osm()
        .with_file_cache_checked(cache_path.clone())
        .build()
        .expect("failed to create layer");

    raster_layer.set_fade_in_duration(web_time::Duration::ZERO);

    let map = MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(raster_layer)
        .build();

    let self_placed: SelfPlacedHandle = Default::default();

    let handlers = create_default_handlers(platform.dispatcher.clone(), self_placed.clone());

    let mut native_options = eframe::NativeOptions::default();

    native_options.viewport = native_options
        .viewport
        .with_inner_size([1200.0, 800.0])
        .with_icon(load_icon());

    galileo_egui::InitBuilder::new(map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_handlers(
            handlers
                .into_iter()
                .map(|h| Box::new(h) as Box<dyn UserEventHandler>)
                .collect(),
        )
        .with_app_name("Felrax")
        .with_app_builder(move |map_state, cc| {
            Box::new(FelraxUi::new(
                map_state,
                platform.dispatcher.clone(),
                cc,
                platform.clone(),
                cache_path.clone(),
                self_placed.clone(),
            ))
        })
        .init()
        .expect("Couldn't create desktop window");
}
