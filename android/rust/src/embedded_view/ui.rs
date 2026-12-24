use super::super::create_handlers;
use super::renderer::SurfaceRenderer;
use super::Command;
use eframe::egui;
use felrax_core::{runtime::RuntimeHandle, ui_profile};
use felrax_egui::{FelraxUi, UiRuntime, UiStateHandle};
use galileo::SharedMap;
use galileo_egui::{EguiMapOptions, EguiMapState};
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

pub(super) struct NativeMapUi {
    pub(super) context: egui::Context,
    ui: FelraxUi,
    map: SharedMap,
    started: Instant,
    pixels_per_point: f32,
    last_frame: Instant,
}

const MAP_RENDER_SCALE: f32 = ui_profile::EMBEDDED_MAP_RENDER_SCALE;

impl NativeMapUi {
    pub(super) fn new(
        runtime: RuntimeHandle,
        renderer: &SurfaceRenderer,
        data_dir: PathBuf,
        pixels_per_point: f32,
        repaint_sender: mpsc::Sender<Command>,
    ) -> Self {
        ui_profile::set_embedded_host(true);
        let context = egui::Context::default();
        context.set_pixels_per_point(pixels_per_point);
        context.add_plugin(egui::text_selection::LabelSelectionState::default());
        context.set_request_repaint_callback(move |info| {
            if info.delay != Duration::MAX {
                let _ = repaint_sender.send(Command::Repaint(Instant::now() + info.delay));
            }
        });
        let initial_logical_size = [
            renderer.config.width as f64 / pixels_per_point.max(1.0) as f64,
            renderer.config.height as f64 / pixels_per_point.max(1.0) as f64,
        ];
        let initial_physical_size = [
            (renderer.config.width as f32 * MAP_RENDER_SCALE)
                .round()
                .max(1.0) as u32,
            (renderer.config.height as f32 * MAP_RENDER_SCALE)
                .round()
                .max(1.0) as u32,
        ];
        let map = runtime.map();
        map.write().reset_renderer_cache();
        let map_state = EguiMapState::new_shared_with_initial_size(
            map.clone(),
            context.clone(),
            renderer.render_state.clone(),
            create_handlers(&runtime),
            EguiMapOptions::default()
                .with_render_scale(MAP_RENDER_SCALE)
                .with_antialiasing(false),
            initial_logical_size,
            initial_physical_size,
        );
        let ui = FelraxUi::new_hosted(
            map_state,
            UiRuntime::embedded(runtime),
            &context,
            data_dir.join("tile_cache"),
            UiStateHandle::default(),
        );
        Self {
            context,
            ui,
            map,
            started: Instant::now(),
            pixels_per_point,
            last_frame: Instant::now(),
        }
    }

    pub(super) fn frame(
        &mut self,
        width: u32,
        height: u32,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let pixels_per_point = self.pixels_per_point;
        let size = egui::vec2(
            width as f32 / pixels_per_point,
            height as f32 / pixels_per_point,
        );
        let events = events
            .into_iter()
            .map(|event| match event {
                egui::Event::Touch {
                    device_id,
                    id,
                    phase,
                    pos,
                    force,
                } => egui::Event::Touch {
                    device_id,
                    id,
                    phase,
                    pos: egui::Pos2::new(pos.x / pixels_per_point, pos.y / pixels_per_point),
                    force,
                },
                egui::Event::PointerMoved(pos) => egui::Event::PointerMoved(egui::Pos2::new(
                    pos.x / pixels_per_point,
                    pos.y / pixels_per_point,
                )),
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => egui::Event::PointerButton {
                    pos: egui::Pos2::new(pos.x / pixels_per_point, pos.y / pixels_per_point),
                    button,
                    pressed,
                    modifiers,
                },
                event => event,
            })
            .collect();
        let now = Instant::now();
        let predicted_dt = now
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(1.0 / 240.0, 1.0 / 15.0);
        self.last_frame = now;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(self.started.elapsed().as_secs_f64()),
            predicted_dt,
            events,
            ..Default::default()
        };
        self.context.run_ui(input, |root| self.ui.show_ui(root))
    }

    pub(super) fn trim_memory(&mut self, aggressive: bool) {
        self.ui.trim_map_memory(aggressive);
        self.context.request_repaint();
    }
}

impl Drop for NativeMapUi {
    fn drop(&mut self) {
        self.map.write().reset_renderer_cache();
        ui_profile::set_embedded_host(false);
    }
}
