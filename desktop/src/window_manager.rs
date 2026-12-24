use crate::create_handlers;
use eframe::egui_wgpu::{WgpuSetup, WgpuSetupExisting};
use felrax_core::runtime::RuntimeHandle;
use felrax_egui::{FelraxUi, UiRuntime, UiStateHandle};
use galileo_egui::{EguiMapOptions, EguiMapState};
use std::{error::Error, path::PathBuf, time::Instant};

#[cfg(target_os = "linux")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(crate) struct DesktopWindowManager {
    runtime: RuntimeHandle,
    cache_path: PathBuf,
    menu_state: UiStateHandle,
    native_options: eframe::NativeOptions,
    gpu: Option<WgpuSetupExisting>,
}

impl DesktopWindowManager {
    pub(crate) fn new(
        runtime: RuntimeHandle,
        cache_path: PathBuf,
        menu_state: UiStateHandle,
        native_options: eframe::NativeOptions,
    ) -> Self {
        Self {
            runtime,
            cache_path,
            menu_state,
            native_options,
            gpu: None,
        }
    }

    pub(crate) fn run(mut self) -> Result<(), Box<dyn Error>> {
        let result = self.run_windows();
        felrax_egui::shutdown_tray();
        // The runtime worker must finish GPU cleanup before the process exits.
        self.runtime.shutdown();
        result
    }

    fn run_windows(&mut self) -> Result<(), Box<dyn Error>> {
        loop {
            self.run_window()?;
            if !felrax_egui::wait_for_window_reopen() {
                return Ok(());
            }
            log::info!("Reopening desktop window");
        }
    }

    fn run_window(&mut self) -> Result<(), Box<dyn Error>> {
        if let Some(gpu) = self.gpu.take() {
            // The map survives tray close and can still hold resources from this device.
            self.native_options.wgpu_options.wgpu_setup = WgpuSetup::Existing(gpu);
        }
        let started = Instant::now();
        eframe::run_native(
            "Felrax",
            self.native_options.clone(),
            Box::new(|cc| {
                #[cfg(target_os = "linux")]
                felrax_egui::set_wayland_window(matches!(
                    cc.window_handle().map(|handle| handle.as_raw()),
                    Ok(RawWindowHandle::Wayland(_))
                ));

                let render_state = cc
                    .wgpu_render_state
                    .clone()
                    .ok_or("wgpu render state is unavailable")?;
                self.gpu = Some(WgpuSetupExisting {
                    instance: render_state.instance.clone(),
                    adapter: render_state.adapter.clone(),
                    device: render_state.device.clone(),
                    queue: render_state.queue.clone(),
                });
                let map = self.runtime.map();
                let logical_size = {
                    map.try_read().map_or([1.0, 1.0], |map| {
                        let size = map.view().size();
                        [size.width().max(1.0), size.height().max(1.0)]
                    })
                };
                let scale = f64::from(cc.egui_ctx.pixels_per_point());
                let physical_size = [
                    (logical_size[0] * scale).round().clamp(1.0, 8192.0) as u32,
                    (logical_size[1] * scale).round().clamp(1.0, 8192.0) as u32,
                ];
                let map_state = EguiMapState::new_shared_with_initial_size(
                    map,
                    cc.egui_ctx.clone(),
                    render_state,
                    create_handlers(&self.runtime),
                    EguiMapOptions::default(),
                    logical_size,
                    physical_size,
                );
                let app = FelraxUi::new(
                    map_state,
                    UiRuntime::embedded(self.runtime.clone()),
                    cc,
                    self.cache_path.clone(),
                    self.menu_state.clone(),
                );
                log::info!(
                    "Desktop window initialized in {}ms, map={}x{}",
                    started.elapsed().as_millis(),
                    physical_size[0],
                    physical_size[1]
                );
                Ok(Box::new(app))
            }),
        )
        .map_err(|error| format!("Couldn't create desktop window: {error}").into())
    }
}
