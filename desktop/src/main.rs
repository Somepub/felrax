use eframe::{egui::IconData, egui_wgpu::WgpuSetup, wgpu::PowerPreference};
use felrax_core::{
    map::{
        create_draw_handler, create_graphic_handler, create_marker_handler,
        create_selection_handler,
    },
    platform::{PlatformConfig, init_platform},
    runtime::{RuntimeHandle, RuntimeHost, RuntimeOptions},
    text::init_fonts,
};
use felrax_egui::{FelraxUi, UiRuntime, UiStateHandle};
use galileo::{
    Map, MapBuilder,
    control::UserEventHandler,
    layer::{data_provider::remove_parameters_modifier, raster_tile_layer::RasterTileLayerBuilder},
};
use std::{error::Error, path::PathBuf, sync::Arc};

#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
pub static NvOptimusEnablement: u32 = 1;

#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
pub static AmdPowerXpressRequestHighPerformance: u32 = 1;

fn load_icon() -> Result<IconData, Box<dyn Error>> {
    let icon_bytes = include_bytes!("../assets/felrax_logo.png");

    let image = image::load_from_memory(icon_bytes)?.to_rgba8();

    let (width, height) = image.dimensions();

    Ok(IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

fn create_map(tile_cache_dir: PathBuf) -> Result<Map, Box<dyn Error>> {
    let mut raster_layer = RasterTileLayerBuilder::new_osm()
        .with_file_cache_modifier_checked(tile_cache_dir, Box::new(remove_parameters_modifier))
        .build()
        .map_err(|error| format!("failed to create layer: {error}"))?;

    raster_layer.set_fade_in_duration(web_time::Duration::ZERO);

    Ok(MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(raster_layer)
        .build())
}

fn create_handlers(runtime: &RuntimeHandle) -> Vec<Box<dyn UserEventHandler>> {
    let core_state = runtime.map_state();
    let renderer_handle = runtime.renderer();
    let dispatcher_handle = runtime.dispatcher();
    let profile = runtime.profile();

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
            profile,
        )),
    ]
}

fn felrax_data_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("FELRAX_DATA_DIR") {
        return PathBuf::from(path);
    }

    #[cfg(target_os = "windows")]
    if let Some(root) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(root).join("Felrax");
    }

    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Felrax");
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(root) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(root).join("felrax");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("felrax");
        }
    }

    std::env::temp_dir().join("felrax")
}

fn main() -> Result<(), Box<dyn Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(
        "info,felrax=debug,felrax_core=debug,felrax_egui=debug,felrax_desktop=debug,galileo=debug",
    ))
    .init();

    if let Err(error) = ctrlc::set_handler(felrax_egui::request_shutdown) {
        log::warn!("Unable to install Ctrl+C shutdown handler: {error}");
    }

    #[cfg(feature = "hotreload")]
    dioxus_devtools::connect_subsecond();

    let _ = init_fonts();

    let profile_dir = felrax_data_dir();
    std::fs::create_dir_all(&profile_dir)?;
    let cache_path = profile_dir.join("tile_cache");
    log::info!("Using Felrax data directory {}", profile_dir.display());

    let platform = init_platform(
        profile_dir,
        PlatformConfig {
            gps: true,
            defer_gps_start: false,
            ipc: true,
            discovery: true,
            ipc_namespace: std::env::var("FELRAX_IPC_NAMESPACE")
                .unwrap_or_else(|_| "default".to_owned()),
            group_protocol: felrax_core::group::GroupProtocol::Mls,
            group_protocols: felrax_core::group::GroupProtocolConfig::default(),
        },
    )?;

    let map = create_map(cache_path.clone())?;

    let runtime = RuntimeHost::start(RuntimeOptions::desktop(), platform, map)
        .map_err(|error| format!("Failed to start Felrax runtime: {error}"))?;

    #[cfg(feature = "stress-visual")]
    felrax_core::stress::start_visual_workload(&runtime, true);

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
        .with_icon(load_icon()?);

    #[cfg(feature = "android-preview")]
    log::info!(
        "Android UI preview enabled: logical viewport={}x{}",
        window_size[0],
        window_size[1]
    );

    if let WgpuSetup::CreateNew(create_new) = &mut native_options.wgpu_options.wgpu_setup {
        create_new.power_preference = PowerPreference::HighPerformance;

        #[cfg(target_os = "windows")]
        {
            let backend = std::env::var("FELRAX_WGPU_BACKEND")
                .ok()
                .map(|value| value.to_ascii_lowercase())
                .as_deref()
                .map(|value| match value {
                    "dx12" => eframe::wgpu::Backends::DX12,
                    "vulkan" | "vk" => eframe::wgpu::Backends::VULKAN,
                    "gl" | "gles" | "opengl" => eframe::wgpu::Backends::GL,
                    _ => eframe::wgpu::Backends::DX12,
                })
                .unwrap_or(eframe::wgpu::Backends::DX12);

            log::info!("Using wgpu backend preference={backend:?}");

            create_new.instance_descriptor.backends = backend;

            create_new.native_adapter_selector = Some(Arc::new(|adapters, surface| {
                for adapter in adapters {
                    let info = adapter.get_info();

                    log::info!(
                        "Available GPU: name={} backend={:?} type={:?}",
                        info.name,
                        info.backend,
                        info.device_type
                    );
                }

                let adapter = adapters
                    .iter()
                    .filter(|adapter| {
                        surface.map_or(true, |surface| {
                            !surface.get_capabilities(adapter).formats.is_empty()
                        })
                    })
                    .min_by_key(|adapter| match adapter.get_info().device_type {
                        eframe::wgpu::DeviceType::DiscreteGpu => 0,
                        eframe::wgpu::DeviceType::IntegratedGpu => 1,
                        eframe::wgpu::DeviceType::VirtualGpu => 2,
                        eframe::wgpu::DeviceType::Other => 3,
                        eframe::wgpu::DeviceType::Cpu => 4,
                    })
                    .cloned()
                    .ok_or_else(|| "no compatible graphics adapter found".to_owned())?;

                let info = adapter.get_info();

                log::info!(
                    "SELECTED GPU: name={} backend={:?} type={:?}",
                    info.name,
                    info.backend,
                    info.device_type
                );

                Ok(adapter)
            }));
        }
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
                UiRuntime::embedded(runtime_for_app.clone()),
                cc,
                cache_path_for_app.clone(),
                menu_state.clone(),
            ))
        })
        .init()
        .map_err(|error| format!("Couldn't create desktop window: {error}"))?;
    Ok(())
}
