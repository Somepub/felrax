use eframe::egui;
use felrax_core::{
    map::handler::{
        drawing::create_draw_handler, marker::create_marker_handler,
        milgraphic::create_graphic_handler, selection::create_selection_handler,
    },
    platform::{PlatformConfig, init_platform_wasm},
    runtime::wasm::WasmRuntime,
};
use galileo::{
    MapBuilder, control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder,
};
use galileo_egui::{EguiMapState, InitBuilder};
use wasm_bindgen::prelude::*;

struct WasmMapApp {
    map: EguiMapState,
    runtime: WasmRuntime,
}

impl eframe::App for WasmMapApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.runtime.tick();

        egui::CentralPanel::default().show_inside(ui, |ui| {
            self.map.render(ui);
        });

        ui.ctx().request_repaint();
    }
}

#[wasm_bindgen]
pub fn start_map() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();

    let platform =
        init_platform_wasm(PlatformConfig::default()).map_err(|err| JsValue::from_str(&err))?;

    let tile = RasterTileLayerBuilder::new_osm()
        .build()
        .map_err(|err| JsValue::from_str(&format!("failed to create OSM tile layer: {err}")))?;

    let map = MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(tile)
        .build();

    let shared_map = map.into_shared();

    let (runtime, handle) =
        WasmRuntime::start(platform, shared_map.clone()).map_err(|err| JsValue::from_str(&err))?;

    let core_state = handle.map_state();
    let renderer_handle = handle.renderer();
    let dispatcher_handle = handle.dispatcher();

    let (drawing, marker_meta, graphic_meta) = {
        let state = core_state.read();

        (
            state.draw_meta.clone(),
            state.marker_meta.clone(),
            state.graphic_meta.clone(),
        )
    };

    let mut handlers: Vec<Box<dyn UserEventHandler>> = Vec::new();

    handlers.push(boxed_handler(create_draw_handler(
        dispatcher_handle.clone(),
        drawing,
    )));

    handlers.push(boxed_handler(create_graphic_handler(
        dispatcher_handle.clone(),
        graphic_meta,
    )));

    handlers.push(boxed_handler(create_marker_handler(
        dispatcher_handle.clone(),
        marker_meta,
    )));

    handlers.push(boxed_handler(create_selection_handler(
        dispatcher_handle.clone(),
        renderer_handle,
        {
            let core_state = core_state.clone();

            move |uids| {
                *core_state.read().selected_features.write() = uids;
            }
        },
    )));

    let mut runtime = Some(runtime);

    InitBuilder::new_shared_map(shared_map)
        .with_canvas_id("felrax-map")
        .with_logging(true)
        .with_handlers(handlers)
        .with_app_builder(move |map_state, _cc| {
            Box::new(WasmMapApp {
                map: map_state,
                runtime: runtime
                    .take()
                    .expect("Wasm app builder called more than once"),
            })
        })
        .init()
        .map_err(|err| JsValue::from_str(&format!("failed to start map: {err:?}")))?;

    Ok(())
}

fn boxed_handler<T>(handler: T) -> Box<dyn UserEventHandler>
where
    T: UserEventHandler + 'static,
{
    Box::new(handler)
}
