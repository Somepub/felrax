//! Android JNI interface, embedded map renderer, and platform runtime integration.

#![cfg(target_os = "android")]

mod embedded_view;
mod ime;

use android_activity::AndroidApp;
use egui_wgpu::WgpuSetup;
use felrax_core::{
    camera::notify_android_preview_refresh,
    group::GroupProtocol,
    map::{
        create_draw_handler, create_graphic_handler, create_marker_handler,
        create_selection_handler,
    },
    platform::{
        init_platform_with_protocol, jni as platform_jni,
        plugins::{android as android_plugins, PluginManager},
        try_get_platform_context,
    },
    runtime::{RuntimeHandle, RuntimeHost, RuntimeOptions},
    text::init_fonts,
};
use felrax_egui::{FelraxUi, UiRuntime, UiStateHandle};
use galileo::{
    control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder, Map, MapBuilder,
};
use galileo_egui::EguiMapState;
use ime::{with_ime, AndroidImeContext, AndroidImeEditableHandler};
use jni::{
    errors::ThrowRuntimeExAndDefault,
    objects::{Global, JClass, JObject, JString},
    sys::{jboolean, jint},
    Env, EnvUnowned,
};
use log::LevelFilter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::{Mutex as StdMutex, OnceLock};
use std::time::SystemTime;
use wgpu::Backends;

static UI_DESTROYING: AtomicBool = AtomicBool::new(false);

struct AndroidRuntimeState {
    runtime: Option<RuntimeHandle>,
    runtime_data_dir: Option<PathBuf>,
    runtime_protocol: Option<GroupProtocol>,
    egui_context: Option<eframe::egui::Context>,
    ui_started: bool,
    rendering_active: bool,
}

static ANDROID_STATE: OnceLock<StdMutex<AndroidRuntimeState>> = OnceLock::new();
static ANDROID_RUNTIME_INIT: OnceLock<StdMutex<()>> = OnceLock::new();
static IME_EGUI_CONTEXT: OnceLock<StdMutex<Option<eframe::egui::Context>>> = OnceLock::new();
static IME_INITIALIZATION_ACTIVE: AtomicBool = AtomicBool::new(false);
static APP_FOREGROUND: AtomicBool = AtomicBool::new(false);

fn android_state() -> &'static StdMutex<AndroidRuntimeState> {
    ANDROID_STATE.get_or_init(|| {
        StdMutex::new(AndroidRuntimeState {
            runtime: None,
            runtime_data_dir: None,
            runtime_protocol: None,
            egui_context: None,
            ui_started: false,
            rendering_active: true,
        })
    })
}

fn remember_ime_context(context: eframe::egui::Context) {
    let cell = IME_EGUI_CONTEXT.get_or_init(|| StdMutex::new(None));
    if let Ok(mut current) = cell.lock() {
        *current = Some(context);
    }
}

pub(crate) fn on_android_ime_host_ready() {
    let context = IME_EGUI_CONTEXT
        .get()
        .and_then(|cell| cell.lock().ok())
        .and_then(|current| current.clone());
    let Some(context) = context else {
        return;
    };
    log::info!("Android IME view became available; initializing the IME host");
    init_ime_for_activity(context);
}

fn reset_android_state() {
    felrax_egui::clear_keyboard_host();
    if let Some(cell) = IME_EGUI_CONTEXT.get() {
        if let Ok(mut context) = cell.lock() {
            *context = None;
        }
    }
    if let Ok(mut state) = android_state().lock() {
        state.ui_started = false;
        state.egui_context = None;
        state.rendering_active = true;
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxActivity_nativeRequestRedraw(
    _env: ::jni::EnvUnowned<'_>,
    _activity: ::jni::objects::JObject,
) {
    if let Ok(state) = android_state().lock() {
        if !state.rendering_active {
            return;
        }
        if let Some(ctx) = &state.egui_context {
            ctx.request_repaint();
        }
        if let Some(runtime) = &state.runtime {
            runtime.wake();
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxActivity_nativeRequestMemoryTrim(
    _env: ::jni::EnvUnowned<'_>,
    _activity: ::jni::objects::JObject,
    aggressive: jboolean,
) {
    felrax_egui::request_memory_trim(aggressive);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxActivity_nativeSetRenderingActive(
    _env: ::jni::EnvUnowned<'_>,
    _activity: ::jni::objects::JObject,
    active: jboolean,
) {
    if let Ok(mut state) = android_state().lock() {
        state.rendering_active = active;
    }
    if active {
        notify_android_preview_refresh();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxActivity_nativeSetAppForeground(
    _env: ::jni::EnvUnowned<'_>,
    _activity: ::jni::objects::JObject,
    foreground: jboolean,
) {
    APP_FOREGROUND.store(foreground, Ordering::Release);
    if let Some(context) = try_get_platform_context() {
        context.notifications.set_app_foreground(foreground);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_FelraxActivity_nativeResetUiState(
    _env: ::jni::EnvUnowned<'_>,
    _activity: ::jni::objects::JObject,
) {
    UI_DESTROYING.store(true, Ordering::Release);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_isRuntimeRunning(
    _env: EnvUnowned<'_>,
    _class: JObject<'_>,
) -> jboolean {
    android_state().lock().is_ok_and(|state| {
        state
            .runtime
            .as_ref()
            .is_some_and(RuntimeHandle::is_running)
    })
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
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_android_main(app)));
    UI_DESTROYING.store(false, Ordering::Release);
    reset_android_state();
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            log::error!("Android startup failed: {error}");
        }
        Err(_) => {
            log::error!("Android startup panicked");
        }
    }
}

fn run_android_main(app: AndroidApp) -> Result<(), String> {
    let startup_started = web_time::Instant::now();
    init_android_logger();

    log::debug!(
        "Android startup logger ready elapsed={:?}",
        startup_started.elapsed()
    );

    platform_jni::init(&app)
        .map_err(|error| format!("Failed to initialize Android JNI: {error:?}"))?;

    let already_started = android_state()
        .lock()
        .map(|mut state| {
            let already_started = state.ui_started;
            state.ui_started = true;
            already_started
        })
        .map_err(|_| "Android runtime state lock poisoned".to_owned())?;
    if already_started {
        log::warn!("Native UI recreation requested in retained process; restarting cleanly");
        if let Err(err) = platform_jni::with_activity(|env, activity| {
            env.call_method(
                activity,
                jni::jni_str!("recoverNativeRecreation"),
                jni::jni_sig!("()V"),
                &[],
            )
            .map_err(|e| format!("FelraxActivity.recoverNativeRecreation failed: {e:?}"))?;
            Ok(())
        }) {
            log::error!("Unable to schedule native recreation recovery: {err}");
        }
        return Ok(());
    }

    android_plugins::init()
        .map_err(|error| format!("Failed to initialize Android plugin JNI: {error:?}"))?;
    log::debug!(
        "Android startup JNI ready elapsed={:?}",
        startup_started.elapsed()
    );

    init_fonts();
    log::debug!(
        "Android startup fonts ready elapsed={:?}",
        startup_started.elapsed()
    );

    let data_dir = app
        .internal_data_path()
        .ok_or_else(|| "Android internal data path missing".to_owned())?;
    let data_dir = resolve_android_runtime_data_dir(&data_dir, GroupProtocol::StaticGroupKey);

    let tile_cache_dir = data_dir.join("tile_cache");
    std::fs::create_dir_all(&tile_cache_dir)
        .map_err(|error| format!("Failed to create tile cache dir: {error}"))?;

    let runtime = ensure_android_runtime(&data_dir, GroupProtocol::StaticGroupKey)?;
    runtime
        .context()
        .notifications
        .set_app_foreground(APP_FOREGROUND.load(Ordering::Acquire));
    log::debug!(
        "Android startup runtime ready elapsed={:?}",
        startup_started.elapsed()
    );

    let handlers = create_handlers(&runtime);
    let menu_state = UiStateHandle::default();

    let mut native_options = eframe::NativeOptions {
        persist_window: false,
        persistence_path: None,
        ..Default::default()
    };

    match &mut native_options.wgpu_options.wgpu_setup {
        WgpuSetup::CreateNew(create_new) => {
            create_new.instance_descriptor.backends = Backends::GL;

            create_new.native_adapter_selector = Some(Arc::new(|adapters, surface| {
                for adapter in adapters {
                    let info = adapter.get_info();

                    log::info!(
                        "Available GPU: name={} backend={:?} type={:?}",
                        info.name,
                        info.backend,
                        info.device_type,
                    );
                }

                let adapter = adapters
                    .iter()
                    .find(|adapter| {
                        surface.is_none_or(|surface| {
                            !surface.get_capabilities(adapter).formats.is_empty()
                        })
                    })
                    .ok_or_else(|| "No compatible graphics adapter found".to_owned())?;

                let info = adapter.get_info();

                log::info!(
                    "Selected GPU: name={} backend={:?} type={:?}",
                    info.name,
                    info.backend,
                    info.device_type,
                );

                Ok(adapter.clone())
            }));
        }

        WgpuSetup::Existing(_) => {}
    }

    let shared_map = runtime.map();
    let runtime_for_app = runtime.clone();
    let tile_cache_dir_for_app = tile_cache_dir.clone();
    let result = run_ui_loop(
        app,
        native_options,
        Box::new(move |cc| {
            let map_state = EguiMapState::new_shared(
                shared_map,
                cc.egui_ctx.clone(),
                cc.wgpu_render_state.clone().expect("WGPU render state"),
                handlers,
                Default::default(),
            );
            log::debug!(
                "Android startup graphics ready elapsed={:?}",
                startup_started.elapsed()
            );
            remember_ime_context(cc.egui_ctx.clone());
            if let Ok(mut state) = android_state().lock() {
                state.egui_context = Some(cc.egui_ctx.clone());
            }
            init_ime_for_activity(cc.egui_ctx.clone());

            let ui = FelraxUi::new(
                map_state,
                UiRuntime::embedded(runtime_for_app.clone()),
                cc,
                tile_cache_dir_for_app.clone(),
                menu_state.clone(),
            );
            if let Err(err) = platform_jni::with_activity(|env, activity| {
                env.call_method(
                    activity,
                    jni::jni_str!("markNativeUiReady"),
                    jni::jni_sig!("()V"),
                    &[],
                )
                .map_err(|e| format!("FelraxActivity.markNativeUiReady failed: {e:?}"))?;
                Ok(())
            }) {
                log::warn!("Unable to mark Android UI ready: {err}");
            }
            log::debug!(
                "Android startup UI ready elapsed={:?}",
                startup_started.elapsed()
            );
            Ok(Box::new(ui))
        }),
    );
    if matches!(
        result,
        Err(eframe::Error::WinitEventLoop(
            winit::error::EventLoopError::RecreationAttempt
        ))
    ) {
        log::warn!("Android native event loop cannot be reused; requesting a fresh UI process");
        if let Err(error) = platform_jni::with_activity(|env, activity| {
            env.call_method(
                activity,
                jni::jni_str!("recoverNativeRecreation"),
                jni::jni_sig!("()V"),
                &[],
            )
            .map_err(|error| format!("FelraxActivity.recoverNativeRecreation failed: {error:?}"))?;
            Ok(())
        }) {
            log::error!("Unable to request Android native UI recovery: {error}");
        }
        return Ok(());
    }
    result.map_err(|error| format!("Couldn't create Android window: {error:?}"))?;

    Ok(())
}

// NativeActivity waits for android_main to return. Winit 0.30 consumes Destroy
// without exiting its loop, so check the activity flag after each native poll.
// Android's destroy command wakes a suspended poll even without a render surface.
fn run_ui_loop(
    app: AndroidApp,
    options: eframe::NativeOptions,
    creator: eframe::AppCreator<'static>,
) -> eframe::Result {
    use winit::platform::android::EventLoopBuilderExtAndroid as _;
    use winit::platform::pump_events::{EventLoopExtPumpEvents as _, PumpStatus};
    let executor =
        tokio::runtime::Runtime::new().map_err(|e| eframe::Error::AppCreation(Box::new(e)))?;
    let _guard = executor.enter();
    let mut events = winit::event_loop::EventLoop::with_user_event()
        .with_android_app(app)
        .build()?;
    let mut application = eframe::create_native("Felrax", options, creator, &events);
    while !UI_DESTROYING.load(Ordering::Acquire) {
        if let PumpStatus::Exit(_) = events.pump_app_events(None, &mut application) {
            break;
        }
    }
    drop(application);
    drop(_guard);
    executor.shutdown_background();
    Ok(())
}

fn ensure_android_runtime(
    data_dir: impl AsRef<Path>,
    default_protocol: GroupProtocol,
) -> Result<RuntimeHandle, String> {
    let _init_guard = ANDROID_RUNTIME_INIT
        .get_or_init(|| StdMutex::new(()))
        .lock()
        .map_err(|_| "Android runtime initialization lock poisoned".to_owned())?;
    let data_dir = resolve_android_runtime_data_dir(data_dir.as_ref(), default_protocol);
    if let Ok(mut state) = android_state().lock() {
        if let Some(runtime) = state.runtime.as_ref() {
            if runtime.is_running() {
                if state.runtime_data_dir.as_ref() != Some(&data_dir)
                    || state.runtime_protocol != Some(default_protocol)
                {
                    return Err(format!(
                        "Android runtime is already active for data directory {} and protocol {:?}; requested {} and {:?}",
                        state
                            .runtime_data_dir
                            .as_deref()
                            .unwrap_or_else(|| Path::new("<unknown>"))
                            .display(),
                        state.runtime_protocol,
                        data_dir.display(),
                        default_protocol,
                    ));
                }
                return Ok(runtime.clone());
            }
            log::warn!("Discarding stopped Android runtime before restart");
            state.runtime = None;
            state.runtime_data_dir = None;
            state.runtime_protocol = None;
        }
    }

    let tile_cache_dir = data_dir.join("tile_cache");
    std::fs::create_dir_all(&tile_cache_dir)
        .map_err(|error| format!("Failed to create tile cache dir: {error}"))?;

    let platform = init_platform_with_protocol(data_dir.clone(), default_protocol)
        .map_err(|error| format!("Failed to initialize Android platform: {error:?}"))?;
    let map = create_map(tile_cache_dir)?;
    let runtime = RuntimeHost::start(RuntimeOptions::android(), platform, map)
        .map_err(|error| format!("Failed to start Android runtime: {error:?}"))?;
    let mut state = android_state()
        .lock()
        .map_err(|_| "Android runtime state lock poisoned".to_owned())?;
    log::info!(
        "Android runtime initialized data_dir={} protocol={:?}",
        data_dir.display(),
        default_protocol,
    );
    state.runtime = Some(runtime.clone());
    state.runtime_data_dir = Some(data_dir);
    state.runtime_protocol = Some(default_protocol);
    Ok(runtime)
}

fn resolve_android_runtime_data_dir(data_dir: &Path, protocol: GroupProtocol) -> PathBuf {
    if protocol != GroupProtocol::StaticGroupKey {
        return data_dir.to_path_buf();
    }

    if data_dir.file_name().and_then(|name| name.to_str()) == Some("static-group-key")
        && data_dir
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            == Some("protocols")
    {
        return data_dir.to_path_buf();
    }

    let namespaced_data_dir = data_dir.join("protocols").join("static-group-key");
    let data_modified = profile_modified_at(data_dir);
    let namespaced_modified = profile_modified_at(&namespaced_data_dir);
    if namespaced_modified
        .is_some_and(|modified| data_modified.is_none_or(|current| modified > current))
    {
        namespaced_data_dir
    } else {
        data_dir.to_path_buf()
    }
}

fn profile_modified_at(data_dir: &Path) -> Option<SystemTime> {
    ["profile.enc", "profile.enc.bak"]
        .into_iter()
        .filter_map(|name| std::fs::metadata(data_dir.join(name)).ok()?.modified().ok())
        .max()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_startRuntime(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    context: JObject<'_>,
    data_dir: JString<'_>,
    activate_embedded_transport: jboolean,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        Ok(start_runtime_internal(
            env,
            context,
            data_dir,
            activate_embedded_transport,
            GroupProtocol::StaticGroupKey.code(),
        ))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_startRuntimeWithProtocol(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    context: JObject<'_>,
    data_dir: JString<'_>,
    activate_embedded_transport: jboolean,
    protocol: jint,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        Ok(start_runtime_internal(
            env,
            context,
            data_dir,
            activate_embedded_transport,
            protocol as u32,
        ))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

fn start_runtime_internal(
    env: &mut Env<'_>,
    context: JObject<'_>,
    data_dir: JString<'_>,
    activate_embedded_transport: jboolean,
    protocol: u32,
) -> jboolean {
    let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        init_android_logger();
        platform_jni::init_from_context(env, context)?;
        android_plugins::init()?;
        let data_dir = data_dir
            .try_to_string(env)
            .map_err(|error| format!("unable to read runtime data directory: {error:?}"))?;
        let data_dir = PathBuf::from(data_dir);
        std::fs::create_dir_all(&data_dir)
            .map_err(|error| format!("unable to create runtime data directory: {error}"))?;
        let default_protocol = GroupProtocol::from_code(protocol)
            .ok_or_else(|| format!("unsupported Felrax group protocol code {protocol}"))?;
        if !default_protocol.is_available() {
            return Err(format!(
                "Felrax group protocol {} is not compiled in",
                default_protocol.label()
            ));
        }
        ensure_android_runtime(data_dir, default_protocol)?;
        if activate_embedded_transport {
            for plugin in PluginManager::discover()
                .into_iter()
                .filter(|plugin| plugin.development)
            {
                if let Err(error) = PluginManager::activate_development(&plugin) {
                    log::warn!("Unable to activate embedded plugin {}: {error}", plugin.id);
                }
            }
        }
        Ok::<_, String>(())
    }));
    match started {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            log::error!("Unable to start embedded Felrax runtime: {error}");
            false
        }
        Err(_) => {
            log::error!("Embedded Felrax runtime panicked during startup");
            false
        }
    }
}

fn init_android_logger() {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("felrax-app")
            .with_max_level(LevelFilter::Debug)
            .with_filter(
                android_logger::FilterBuilder::new()
                    .parse("off,felrax_core=debug,felrax_egui=debug,felrax_android=debug,galileo=debug")
                    .build(),
            ),
    );
}

fn create_map(tile_cache_dir: std::path::PathBuf) -> Result<Map, String> {
    let mut raster_layer = RasterTileLayerBuilder::new_osm()
        .with_file_cache_modifier_checked(
            tile_cache_dir,
            Box::new(galileo::layer::data_provider::remove_parameters_modifier),
        )
        .build()
        .map_err(|error| format!("failed to create raster tile layer: {error:?}"))?;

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

pub(crate) fn init_ime_for_embedded_activity(
    egui_ctx: eframe::egui::Context,
    activity: &Global<JObject<'static>>,
) -> Result<(), String> {
    remember_ime_context(egui_ctx.clone());
    platform_jni::with_env(|env| {
        let activity = env
            .new_local_ref(activity.as_obj())
            .map_err(|error| format!("new_local_ref(activity) failed: {error:?}"))?;
        platform_jni::set_activity(env, &activity)?;
        let ime_context = AndroidImeContext::new(env, &activity)
            .map_err(|error| format!("AndroidImeContext::new: {error:#}"))?;
        ime::init_global(ime_context, EguiImeHandler::new(egui_ctx));
        ime::install_keyboard_host();
        Ok(())
    })
}

fn init_ime_for_activity(egui_ctx: eframe::egui::Context) {
    if IME_INITIALIZATION_ACTIVE.swap(true, Ordering::AcqRel) {
        return;
    }

    let result = platform_jni::with_activity(|env, activity| {
        AndroidImeContext::new(env, &activity)
            .map_err(|error| format!("AndroidImeContext::new: {error:#}"))
    });
    match result {
        Ok(ime_context) => {
            ime::init_global(ime_context, EguiImeHandler::new(egui_ctx.clone()));
            ime::install_keyboard_host();
            egui_ctx.request_repaint();
            log::info!("Android IME host initialized");
        }
        Err(error) => {
            log::error!("Unable to initialize Android IME host: {error}");
        }
    }
    IME_INITIALIZATION_ACTIVE.store(false, Ordering::Release);
}
