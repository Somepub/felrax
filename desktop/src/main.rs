//! Desktop application startup and event-loop coordination.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::{
    egui::IconData,
    egui_wgpu::WgpuSetup,
    wgpu::{Backends, PowerPreference},
};
#[cfg(feature = "stress-visual")]
use felrax_core::stress::start_visual_workload;
use felrax_core::{
    group::GroupProtocol,
    map::{
        create_draw_handler, create_graphic_handler, create_marker_handler,
        create_selection_handler,
    },
    platform::init_platform,
    runtime::{RuntimeHandle, RuntimeHost, RuntimeOptions},
    text::init_fonts,
};
use felrax_egui::UiStateHandle;
use galileo::{
    Map, MapBuilder,
    control::UserEventHandler,
    layer::{data_provider::remove_parameters_modifier, raster_tile_layer::RasterTileLayerBuilder},
};
use std::{error::Error, path::PathBuf, sync::Arc};

mod single_instance;
mod window_manager;

use window_manager::DesktopWindowManager;

fn load_icon() -> Result<IconData, Box<dyn Error>> {
    let icon_bytes = include_bytes!("../../crates/felrax-core/assets/imgs/felrax-logo.png");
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
        .with_latlon(20.0, 0.0)
        .with_z_level(2)
        .with_layer(raster_layer)
        .build())
}

fn create_handlers(runtime: &RuntimeHandle) -> Vec<Box<dyn UserEventHandler>> {
    let core_state = runtime.map_state();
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

    #[cfg(target_os = "linux")]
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

fn felrax_instance_scope(data_dir: &std::path::Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    let user_home = std::env::var_os("USERPROFILE");
    #[cfg(not(target_os = "windows"))]
    let user_home = std::env::var_os("HOME");

    user_home
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir.to_path_buf())
}

fn main() -> Result<(), Box<dyn Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(
        "info,felrax=debug,felrax_core=debug,felrax_egui=debug,felrax_desktop=debug,galileo=warn",
    ))
    .init();

    if let Err(error) = ctrlc::set_handler(felrax_egui::request_shutdown) {
        log::warn!("Unable to install Ctrl+C shutdown handler: {error}");
    }

    #[cfg(feature = "hotreload")]
    dioxus_devtools::connect_subsecond();

    init_fonts();

    let profile_dir = felrax_data_dir();
    std::fs::create_dir_all(&profile_dir)?;
    let Some(_single_instance) =
        single_instance::SingleInstance::acquire(&felrax_instance_scope(&profile_dir))?
    else {
        log::info!("Another Felrax instance is running; requested its window to open");
        return Ok(());
    };
    let cache_path = profile_dir.join("tile_cache");
    let eframe_state_path = profile_dir.join("desktop-egui-state-v2.ron");
    log::info!("Using Felrax data directory {}", profile_dir.display());

    let platform = init_platform(profile_dir, GroupProtocol::StaticGroupKey)?;

    let map = create_map(cache_path.clone())?;

    let runtime = RuntimeHost::start(RuntimeOptions::desktop(), platform, map)
        .map_err(|error| format!("Failed to start Felrax runtime: {error}"))?;

    #[cfg(feature = "stress-visual")]
    start_visual_workload(&runtime, true);

    let menu_state = UiStateHandle::default();

    let mut native_options = eframe::NativeOptions {
        persist_window: false,
        persistence_path: Some(eframe_state_path),
        ..Default::default()
    };

    let window_title = "Felrax";

    native_options.viewport = native_options
        .viewport
        .with_maximized(true)
        .with_title(window_title)
        .with_icon(load_icon()?);

    #[cfg(target_os = "linux")]
    {
        native_options.viewport = native_options.viewport.with_app_id("felrax");
    }

    if let WgpuSetup::CreateNew(create_new) = &mut native_options.wgpu_options.wgpu_setup {
        create_new.power_preference = PowerPreference::HighPerformance;
        create_new.instance_descriptor.backends = Backends::VULKAN;

        #[cfg(target_os = "linux")]
        let prefer_integrated = std::env::var("FELRAX_PREFER_INTEGRATED_GPU")
            .is_ok_and(|value| matches!(value.to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
        #[cfg(not(target_os = "linux"))]
        let prefer_integrated = false;

        if prefer_integrated {
            log::info!("Integrated GPU preference enabled by FELRAX_PREFER_INTEGRATED_GPU");
        }
        #[cfg(target_os = "linux")]
        let wayland_session = std::env::var_os("WAYLAND_DISPLAY")
            .is_some_and(|value| !value.is_empty())
            && !std::env::var("WINIT_UNIX_BACKEND")
                .is_ok_and(|value| value.eq_ignore_ascii_case("x11"));

        create_new.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
            for adapter in adapters {
                let info = adapter.get_info();

                log::info!(
                    "Available GPU: name={} backend={:?} type={:?}",
                    info.name,
                    info.backend,
                    info.device_type
                );
            }

            let mut candidates: Vec<_> = adapters
                .iter()
                .filter(|adapter| {
                    surface
                        .is_none_or(|surface| surface.get_default_config(adapter, 1, 1).is_some())
                })
                .collect();
            candidates.sort_by_key(|adapter| match adapter.get_info().device_type {
                eframe::wgpu::DeviceType::IntegratedGpu if prefer_integrated => 0,
                eframe::wgpu::DeviceType::DiscreteGpu if prefer_integrated => 1,
                eframe::wgpu::DeviceType::DiscreteGpu => 0,
                eframe::wgpu::DeviceType::IntegratedGpu => 1,
                eframe::wgpu::DeviceType::VirtualGpu => 2,
                eframe::wgpu::DeviceType::Other => 3,
                eframe::wgpu::DeviceType::Cpu => 4,
            });

            let adapter = candidates
                .into_iter()
                .find(|_adapter| {
                    #[cfg(target_os = "linux")]
                    {
                        !wayland_session
                            || surface.is_none_or(|surface| {
                                wayland_adapter_can_present(_adapter, surface)
                            })
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        true
                    }
                })
                .cloned()
                .ok_or_else(|| "no compatible graphics adapter found".to_owned())?;

            let info = adapter.get_info();

            log::info!(
                "Selected GPU: name={} backend={:?} type={:?}",
                info.name,
                info.backend,
                info.device_type
            );

            Ok(adapter)
        }));
    }

    log::info!("Starting Felrax desktop application");
    DesktopWindowManager::new(runtime, cache_path, menu_state, native_options).run()
}

#[cfg(target_os = "linux")]
fn wayland_adapter_can_present(
    adapter: &eframe::wgpu::Adapter,
    surface: &eframe::wgpu::Surface<'_>,
) -> bool {
    let Some(config) = surface.get_default_config(adapter, 1, 1) else {
        return false;
    };
    let Ok((device, _queue)) = pollster::block_on(adapter.request_device(&Default::default()))
    else {
        log::warn!(
            "Unable to create Wayland presentation probe device for {}",
            adapter.get_info().name
        );
        return false;
    };
    let scope = device.push_error_scope(eframe::wgpu::ErrorFilter::Validation);
    surface.configure(&device, &config);
    if let Some(error) = pollster::block_on(scope.pop()) {
        log::warn!(
            "GPU {} cannot present to the native Wayland surface; trying the next GPU: {error}",
            adapter.get_info().name
        );
        return false;
    }
    true
}
