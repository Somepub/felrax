#![cfg(target_os = "android")]

use android_activity::{AndroidApp, MainEvent, PollEvent};
use egui_wgpu::WgpuSetup;
use felrax_core::{
    map::{
        create_draw_handler, create_graphic_handler, create_marker_handler,
        create_selection_handler,
    },
    platform::{
        ime::{init_global, with_ime, AndroidImeContext, AndroidImeEditableHandler},
        init_platform, jni as platform_jni,
        plugins::android as android_plugins,
        PlatformConfig,
    },
    runtime::{RuntimeHandle, RuntimeHost, RuntimeOptions},
    text::init_fonts,
};
use felrax_egui::{FelraxUi, UiStateHandle};
use galileo::{
    control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder, Map, MapBuilder,
};
use galileo_egui::InitBuilder;
use log::LevelFilter;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    OnceLock,
};
use wgpu::Backends;

static ANDROID_RUNTIME: OnceLock<RuntimeHandle> = OnceLock::new();
static ANDROID_EGUI_CONTEXT: OnceLock<eframe::egui::Context> = OnceLock::new();
static ANDROID_UI_STARTED: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_FelraxActivity_nativeRequestRedraw(
    _env: ::jni::JNIEnv,
    _activity: ::jni::objects::JObject,
) {
    if let Some(ctx) = ANDROID_EGUI_CONTEXT.get() {
        ctx.request_repaint();
    }
    if let Some(runtime) = ANDROID_RUNTIME.get() {
        runtime.map().write().redraw();
        runtime.wake();
    }
}

pub struct EguiImeHandler {
    egui_ctx: eframe::egui::Context,
}

impl EguiImeHandler {
    pub fn new(egui_ctx: eframe::egui::Context) -> Self {
        Self { egui_ctx }
    }
}

impl AndroidImeEditableHandler for EguiImeHandler {
    fn text_updated(&self) {
        self.egui_ctx.request_repaint();
    }

    fn perform_editor_action(&self, action: i32) -> bool {
        const IME_ACTION_DONE: i32 = 6;
        if action != IME_ACTION_DONE {
            return false;
        }

        let _ = with_ime(|ime| {
            if let Some(key) = ime.active_key() {
                ime.hide_keyboard(key);
            }
        });
        self.egui_ctx.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
        self.egui_ctx.request_repaint();
        true
    }
}

#[unsafe(no_mangle)]
pub fn android_main(app: AndroidApp) {
    let startup_started = web_time::Instant::now();
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("felrax-app")
            .with_max_level(LevelFilter::Debug)
            .with_filter(
                android_logger::FilterBuilder::new()
                    .parse("off,felrax_core=debug,felrax_egui=debug,felrax_android=debug")
                    .build(),
            ),
    );

    log::debug!(
        "Android startup logger ready elapsed={:?}",
        startup_started.elapsed()
    );

    platform_jni::init(&app).expect("Failed to initialize Android JNI");

    // winit only permits one Android event loop per process. A foreground
    // service can keep the process alive after the NativeActivity task is
    // removed, so recover through the isolated Kotlin relauncher instead of
    // attempting a second event loop and panicking with RecreationAttempt.
    if ANDROID_UI_STARTED.swap(true, Ordering::AcqRel) {
        log::warn!("Native UI recreation requested in retained process; restarting cleanly");
        if let Err(err) = platform_jni::with_activity(|env, activity| {
            env.call_method(activity, "recoverNativeRecreation", "()V", &[])
                .map_err(|e| format!("FelraxActivity.recoverNativeRecreation failed: {e:?}"))?;
            Ok(())
        }) {
            log::error!("Unable to schedule native recreation recovery: {err}");
        }
        return;
    }

    android_plugins::init(&app).expect("Failed to initialize Android plugin JNI");
    log::debug!(
        "Android startup JNI ready elapsed={:?}",
        startup_started.elapsed()
    );

    let _ = init_fonts();
    log::debug!(
        "Android startup fonts ready elapsed={:?}",
        startup_started.elapsed()
    );

    let data_dir = app
        .internal_data_path()
        .expect("Android internal data path missing");

    let tile_cache_dir = data_dir.join("tile_cache");
    std::fs::create_dir_all(&tile_cache_dir).expect("Failed to create tile cache dir");

    let runtime = ensure_android_runtime(&app);
    log::debug!(
        "Android startup runtime ready elapsed={:?}",
        startup_started.elapsed()
    );

    // The WebView host uses the same native runtime, but must not create a
    // second visible Felrax/egui window.  Keep the NativeActivity alive as a
    // headless runtime owner while the WebView activity is on screen.
    if is_headless_runtime_activity() {
        log::info!("Android headless runtime ready; native UI is disabled");
        let mut destroyed = false;
        while !destroyed {
            app.poll_events(Some(std::time::Duration::from_secs(30)), |event| {
                if matches!(event, PollEvent::Main(MainEvent::Destroy)) {
                    destroyed = true;
                }
            });
        }
        log::info!("Android headless runtime stopped");
        return;
    }

    let handlers = create_handlers(&runtime);
    let menu_state = UiStateHandle::default();

    let persistence_file = data_dir.join("felrax.ron");

    let mut native_options = eframe::NativeOptions::default();
    native_options.android_app = Some(app.clone());
    native_options.persist_window = true;
    native_options.persistence_path = Some(persistence_file);

    match &mut native_options.wgpu_options.wgpu_setup {
        WgpuSetup::CreateNew(create_new) => {
            create_new.instance_descriptor.backends = Backends::GL;
        }
        WgpuSetup::Existing(_) => {}
    }

    let shared_map = runtime.map();
    let runtime_for_app = runtime.clone();
    let tile_cache_dir_for_app = tile_cache_dir.clone();
    InitBuilder::new_shared_map(shared_map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_handlers(handlers)
        .with_app_name("Felrax")
        .with_app_builder(move |map_state, cc| {
            log::debug!(
                "Android startup graphics ready elapsed={:?}",
                startup_started.elapsed()
            );
            init_ime_for_activity(cc.egui_ctx.clone());
            let _ = ANDROID_EGUI_CONTEXT.set(cc.egui_ctx.clone());

            let ui = FelraxUi::new(
                map_state,
                runtime_for_app.clone(),
                cc,
                tile_cache_dir_for_app.clone(),
                menu_state.clone(),
            );
            if let Err(err) = platform_jni::with_activity(|env, activity| {
                env.call_method(activity, "markNativeUiReady", "()V", &[])
                    .map_err(|e| format!("FelraxActivity.markNativeUiReady failed: {e:?}"))?;
                Ok(())
            }) {
                log::warn!("Unable to mark Android UI ready: {err}");
            }
            log::debug!(
                "Android startup UI ready elapsed={:?}",
                startup_started.elapsed()
            );
            Box::new(ui)
        })
        .init()
        .expect("Couldn't create Android window");
}

fn is_headless_runtime_activity() -> bool {
    platform_jni::with_activity(|env, activity| {
        env.call_method(activity, "isHeadlessRuntime", "()Z", &[])
            .map(|value| value.z().unwrap_or(false))
            .map_err(|error| format!("isHeadlessRuntime failed: {error:?}"))
    })
    .unwrap_or(false)
}

fn ensure_android_runtime(app: &AndroidApp) -> RuntimeHandle {
    ANDROID_RUNTIME
        .get_or_init(|| {
            let data_dir = app
                .internal_data_path()
                .expect("Android internal data path missing");

            let tile_cache_dir = data_dir.join("tile_cache");
            std::fs::create_dir_all(&tile_cache_dir).expect("Failed to create tile cache dir");

            let platform = init_platform(data_dir.clone(), PlatformConfig::default(), app)
                .expect("Failed to initialize Android platform");

            let map = create_map(tile_cache_dir);

            RuntimeHost::start(RuntimeOptions::android(), platform, map)
                .expect("Failed to start Android runtime")
        })
        .clone()
}

fn create_map(tile_cache_dir: std::path::PathBuf) -> Map {
    let mut raster_layer = RasterTileLayerBuilder::new_osm()
        .with_file_cache_modifier_checked(
            tile_cache_dir,
            Box::new(galileo::layer::data_provider::remove_parameters_modifier),
        )
        .build()
        .expect("failed to create raster tile layer");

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

fn init_ime_for_activity(egui_ctx: eframe::egui::Context) {
    let ime_context = platform_jni::with_activity(|env, activity| {
        AndroidImeContext::new(env, &activity).map_err(|e| format!("AndroidImeContext::new: {e:#}"))
    })
    .ok();

    if let Some(ctx) = ime_context {
        init_global(ctx, EguiImeHandler::new(egui_ctx));
    }
}
