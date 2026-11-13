//! Map handling for the WebAssembly SDK.

use felrax_core::group::GroupProtocol;
use felrax_core::map::FeatureInput;
use felrax_core::plugin::PluginCommand;

use crate::{hosted, logging, web_store};
use felrax_core::ui_profile;
use felrax_core::{
    map::{
        create_draw_handler, create_graphic_handler, create_marker_handler,
        create_selection_handler,
    },
    platform::{PlatformConfig, init_platform_wasm},
    profile::WasmProfileStorage,
    runtime::wasm::WasmRuntime,
    text::init_fonts,
};
use felrax_egui::{FelraxUi, UiRuntime, UiStateHandle};
use galileo::{
    MapBuilder, control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder,
};
use galileo_egui::InitBuilder;
use std::{cell::RefCell, path::PathBuf, rc::Rc};
use wasm_bindgen::{JsCast, closure::Closure, prelude::*};

thread_local! {
    static RUNTIME_GENERATION: std::cell::Cell<u64> = std::cell::Cell::new(0);
}

fn next_runtime_generation() -> u64 {
    RUNTIME_GENERATION.with(|generation| {
        let next = generation.get() + 1;
        generation.set(next);
        next
    })
}

fn is_current_runtime_generation(generation: u64) -> bool {
    RUNTIME_GENERATION.with(|current| current.get() == generation)
}

fn start_runtime_loop(
    runtime: WasmRuntime,
    generation: u64,
    forwarded_features: Option<crossbeam_channel::Receiver<FeatureInput>>,
    forwarded_commands: Option<crossbeam_channel::Receiver<PluginCommand>>,
) {
    let runtime = Rc::new(RefCell::new(runtime));

    let callback: Rc<RefCell<Option<Closure<dyn FnMut()>>>> = Rc::new(RefCell::new(None));

    let callback_for_loop = callback.clone();
    let runtime_for_loop = runtime.clone();
    let forwarded_features = Rc::new(forwarded_features);
    let forwarded_for_loop = forwarded_features.clone();
    let forwarded_commands = Rc::new(forwarded_commands);
    let commands_for_loop = forwarded_commands.clone();

    let closure = Closure::wrap(Box::new(move || {
        if !is_current_runtime_generation(generation) {
            return;
        }

        runtime_for_loop.borrow_mut().tick();
        if let Some(receiver) = forwarded_for_loop.as_ref() {
            while let Ok(event) = receiver.try_recv() {
                if let Err(error) = hosted::forward_feature(event) {
                    log::error!("Unable to forward hosted canvas command: {error:?}");
                }
            }
        }
        if let Some(receiver) = commands_for_loop.as_ref() {
            while let Ok(command) = receiver.try_recv() {
                if let Err(error) = hosted::forward_command(command) {
                    log::error!("Unable to forward hosted UI command: {error:?}");
                }
            }
        }

        if !is_current_runtime_generation(generation) {
            return;
        }

        if let Some(callback) = callback_for_loop.borrow().as_ref() {
            let Some(window) = web_sys::window() else {
                log::error!("unable to schedule WASM runtime frame: browser window unavailable");
                return;
            };
            if let Err(error) = window.request_animation_frame(callback.as_ref().unchecked_ref()) {
                log::error!("failed to schedule WASM runtime frame: {error:?}");
            }
        }
    }) as Box<dyn FnMut()>);

    *callback.borrow_mut() = Some(closure);

    {
        let callback_ref = callback.borrow();

        let Some(callback) = callback_ref.as_ref() else {
            return;
        };
        let Some(window) = web_sys::window() else {
            log::error!("unable to start WASM runtime loop: browser window unavailable");
            return;
        };
        if let Err(error) = window.request_animation_frame(callback.as_ref().unchecked_ref()) {
            log::error!("failed to start WASM runtime loop: {error:?}");
        }
    }

    std::mem::forget(callback);
}

fn configure_touch_surface() -> Result<(), JsValue> {
    let window =
        web_sys::window().ok_or_else(|| JsValue::from_str("browser window is unavailable"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("browser document is unavailable"))?;
    let canvas = document
        .get_element_by_id("felrax-map")
        .ok_or_else(|| JsValue::from_str("Felrax canvas #felrax-map was not found"))?
        .dyn_into::<web_sys::HtmlCanvasElement>()?;
    canvas.style().set_property("touch-action", "none")?;
    canvas.style().set_property("overscroll-behavior", "none")?;
    Ok(())
}

#[wasm_bindgen(js_name = setCompactUi)]
pub fn set_compact_ui(compact: bool) {
    ui_profile::set_compact_ui(compact);
}

#[wasm_bindgen]
pub async fn start_map() -> Result<(), JsValue> {
    start_map_with_config(PlatformConfig::default(), false).await
}

#[wasm_bindgen]
pub async fn start_hosted_map() -> Result<(), JsValue> {
    start_map_with_config(
        PlatformConfig {
            gps: true,
            defer_gps_start: true,
            ipc: false,
            discovery: false,
            ipc_namespace: "default".to_owned(),
            default_protocol: GroupProtocol::StaticGroupKey,
            wasm_storage: WasmProfileStorage::Memory,
        },
        true,
    )
    .await
}

async fn start_map_with_config(config: PlatformConfig, hosted: bool) -> Result<(), JsValue> {
    web_store::install();
    console_error_panic_hook::set_once();
    logging::init();
    configure_touch_surface()?;

    let _ = init_fonts();

    let mut platform = init_platform_wasm(config)
        .await
        .map_err(|err| JsValue::from_str(&err))?;

    let forwarded_features = hosted.then(|| {
        let (sender, receiver) = crossbeam_channel::unbounded();
        platform.dispatcher.set_feature_forwarder(sender);
        receiver
    });
    let forwarded_commands = hosted.then(|| {
        let (sender, receiver) = crossbeam_channel::unbounded();
        platform
            .context
            .profile_store
            .set_hosted_command_forwarder(sender.clone());
        platform.dispatcher.set_gps_forwarder(sender);
        receiver
    });

    let mut tile = RasterTileLayerBuilder::new_osm()
        .build()
        .map_err(|err| JsValue::from_str(&format!("failed to create OSM tile layer: {err}")))?;

    tile.set_fade_in_duration(web_time::Duration::ZERO);

    let map = MapBuilder::default()
        .with_latlon(20.0, 0.0)
        .with_z_level(2)
        .with_layer(tile)
        .build();

    let shared_map = map.into_shared();

    let (runtime, handle) =
        WasmRuntime::start(platform, shared_map.clone()).map_err(|err| JsValue::from_str(&err))?;

    let core_state = handle.map_state();
    let renderer_handle = handle.renderer();
    let dispatcher_handle = handle.dispatcher();
    let profile = handle.profile();

    if hosted {
        hosted::install(
            dispatcher_handle.clone(),
            handle.profile(),
            core_state.clone(),
        );
    }

    let (drawing, marker_meta, graphic_meta) = {
        let state = core_state.read();

        (
            state.draw_meta.clone(),
            state.marker_meta.clone(),
            state.graphic_meta.clone(),
        )
    };

    let handlers: Vec<Box<dyn UserEventHandler>> = vec![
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
            dispatcher_handle,
            renderer_handle,
            core_state,
            profile,
        )),
    ];

    let menu_state = UiStateHandle::default();
    let handle_for_app = handle.clone();

    let generation = next_runtime_generation();
    start_runtime_loop(runtime, generation, forwarded_features, forwarded_commands);

    let web_options = eframe::WebOptions::default();

    InitBuilder::new_shared_map(shared_map)
        .with_canvas_id("felrax-map")
        .with_web_options(web_options)
        .with_logging(false)
        .with_handlers(handlers)
        .with_app_builder(move |map_state, cc| {
            Box::new(FelraxUi::new(
                map_state,
                UiRuntime::embedded(handle_for_app.clone()),
                cc,
                PathBuf::new(),
                menu_state.clone(),
            ))
        })
        .init()
        .map_err(|err| {
            JsValue::from_str(&format!("failed to start Felrax WASM application: {err:?}"))
        })?;

    Ok(())
}
