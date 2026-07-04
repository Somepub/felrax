use eframe::{egui::IconData, egui_wgpu::WgpuSetup, wgpu::Backends};
use felrax_core::{
    map::handler::{
        drawing::create_draw_handler, marker::create_marker_handler,
        milgraphic::create_graphic_handler, selection::create_selection_handler,
    },
    platform::{PlatformConfig, init_platform},
    runtime::{RuntimeHandle, RuntimeHost, RuntimeOptions},
    text::init_text_service,
};
use felrax_egui::{FelraxUi, UiStateHandle};
use galileo::{
    Map, MapBuilder, control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder,
};
use std::path::PathBuf;

#[cfg(feature = "hotreload")]
use std::sync::Arc;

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

fn create_map(tile_cache_dir: PathBuf) -> Map {
    let mut raster_layer = RasterTileLayerBuilder::new_osm()
        .with_file_cache_checked(tile_cache_dir)
        .build()
        .expect("failed to create layer");

    raster_layer.set_fade_in_duration(web_time::Duration::ZERO);

    MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(raster_layer)
        .build()
}

fn create_handlers(runtime: &RuntimeHandle) -> Vec<Box<dyn UserEventHandler>> {
    let core_state = runtime.map_state();
    let renderer_handle = runtime.renderer();
    let dispatcher_handle = runtime.dispatcher();

    let (drawing, marker_meta, graphic_meta) = {
        let state = core_state.read();

        (
            state.draw_meta.clone(),
            state.marker_meta.clone(),
            state.graphic_meta.clone(),
        )
    };

    vec![
        Box::new(create_draw_handler(dispatcher_handle.clone(), drawing)),
        Box::new(create_graphic_handler(
            dispatcher_handle.clone(),
            graphic_meta,
        )),
        Box::new(create_marker_handler(
            dispatcher_handle.clone(),
            marker_meta,
        )),
        Box::new(create_selection_handler(
            dispatcher_handle.clone(),
            renderer_handle.clone(),
            {
                let core_state = core_state.clone();

                move |uids| {
                    *core_state.read().selected_features.write() = uids;
                }
            },
        )),
    ]
}

fn main() {
    env_logger::init();

    #[cfg(feature = "hotreload")]
    dioxus_devtools::connect_subsecond();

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
    )
    .expect("Failed to initialize platform");

    let map = create_map(cache_path.clone());

    let runtime = RuntimeHost::start(RuntimeOptions::desktop(), platform, map)
        .expect("Failed to start Felrax runtime");

    let handlers = create_handlers(&runtime);
    let menu_state = UiStateHandle::default();

    let mut native_options = eframe::NativeOptions::default();

    native_options.viewport = native_options
        .viewport
        .with_inner_size([1200.0, 800.0])
        .with_icon(load_icon());

    match &mut native_options.wgpu_options.wgpu_setup {
        WgpuSetup::CreateNew(create_new) => {
            create_new.instance_descriptor.backends = Backends::GL;
        }
        WgpuSetup::Existing(_) => {}
    }

    let shared_map = runtime.map();
    let runtime_for_app = runtime.clone();
    let cache_path_for_app = cache_path.clone();

    log::info!("Starting Felrax desktop application");

    galileo_egui::InitBuilder::new_shared_map(shared_map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_handlers(handlers)
        .with_app_name("Felrax")
        .with_app_builder(move |map_state, cc| {
            Box::new(FelraxUi::new(
                map_state,
                runtime_for_app.clone(),
                cc,
                cache_path_for_app.clone(),
                menu_state.clone(),
            ))
        })
        .init()
        .expect("Couldn't create desktop window");
}
