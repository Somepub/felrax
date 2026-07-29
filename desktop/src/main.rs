use eframe::{egui::IconData, egui_wgpu::WgpuSetup, wgpu::Backends};
use felrax_core::{
    map::{
        create_draw_handler, create_graphic_handler, create_marker_handler,
        create_selection_handler,
    },
    platform::{PlatformConfig, init_platform},
    runtime::{RuntimeHandle, RuntimeHost, RuntimeOptions},
    text::init_fonts,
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
    let self_uid = runtime.profile().read().identity.uid.clone();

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
            core_state.clone(),
            self_uid,
        )),
    ]
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    #[cfg(feature = "hotreload")]
    dioxus_devtools::connect_subsecond();

    let _ = init_fonts();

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

    #[cfg(feature = "android-preview")]
    let (window_size, min_window_size, window_title, app_name) = (
        [412.0, 915.0],
        [320.0, 568.0],
        "Felrax — Android Preview",
        "Felrax Android Preview",
    );
    #[cfg(not(feature = "android-preview"))]
    let (window_size, min_window_size, window_title, app_name) =
        ([1200.0, 800.0], [800.0, 600.0], "Felrax", "Felrax");

    #[cfg(feature = "android-preview")]
    {
        // Eframe otherwise restores Felrax's last desktop window geometry before applying the
        // viewport builder. Preview geometry must always start from the requested phone size.
        native_options.persist_window = false;
        native_options.centered = true;
    }

    native_options.viewport = native_options
        .viewport
        .with_inner_size(window_size)
        .with_min_inner_size(min_window_size)
        .with_title(window_title)
        .with_icon(load_icon());

    #[cfg(feature = "android-preview")]
    log::info!(
        "Android UI preview enabled: logical viewport={}x{}",
        window_size[0],
        window_size[1]
    );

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
        .with_app_name(app_name)
        .with_app_builder(move |map_state, cc| {
            #[cfg(feature = "android-preview")]
            cc.egui_ctx
                .send_viewport_cmd(eframe::egui::ViewportCommand::InnerSize(
                    eframe::egui::vec2(window_size[0], window_size[1]),
                ));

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
