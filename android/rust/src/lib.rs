#![cfg(target_os = "android")]

use android_activity::AndroidApp;
use egui_wgpu::WgpuSetup;
use felrax_core::{
    android_ime::{AndroidImeContext, AndroidImeEditableHandler},
    map::handler::{
        drawing::create_draw_handler, marker::create_marker_handler,
        milgraphic::create_graphic_handler, selection::create_selection_handler,
    },
    platform::{init_platform, PlatformConfig},
    text::init_text_service,
    util::jni::init_activity_jni,
};
use felrax_egui::{FelraxUi, UiStateHandle};
use galileo::{
    control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder, MapBuilder,
};
use galileo_egui::InitBuilder;
use jni::{objects::JObject, JavaVM};
use log::LevelFilter;
use wgpu::Backends;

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
}

#[no_mangle]
pub fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(LevelFilter::Debug)
            .with_filter(
                android_logger::FilterBuilder::new()
                    .parse("off,felrax_core=debug,felrax_egui=debug,felrax_android=debug")
                    .build(),
            ),
    );

    init_activity_jni(&app);

    let _ = init_text_service();

    let data_dir = app
        .internal_data_path()
        .expect("Android internal data path missing");

    let tile_cache_dir = data_dir.join("tile_cache");
    std::fs::create_dir_all(&tile_cache_dir).expect("Failed to create tile cache dir");

    let mut platform = init_platform(data_dir.clone(), PlatformConfig::default(), &app)
        .expect("Failed to initialize platform");

    let mut raster_layer = RasterTileLayerBuilder::new_osm()
        .with_file_cache_checked(tile_cache_dir.clone())
        .build()
        .expect("failed to create raster tile layer");

    raster_layer.set_fade_in_duration(web_time::Duration::ZERO);

    let mut map = MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(raster_layer)
        .build();

    platform
        .dispatcher
        .initialize(&mut map)
        .expect("Failed to initialize map renderer");

    let core_state = platform.dispatcher.map_state();
    let renderer_handle = platform.dispatcher.renderer();
    let dispatcher_handle = platform.dispatcher.handle();

    let (drawing, marker_meta, graphic_meta) = {
        let state = core_state.read();

        (
            state.draw_meta.clone(),
            state.marker_meta.clone(),
            state.graphic_meta.clone(),
        )
    };

    let menu_state = UiStateHandle::default();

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
            dispatcher_handle.clone(),
            renderer_handle.clone(),
            {
                let core_state = core_state.clone();

                move |uids| {
                    *core_state.read().selected_features.write() = uids;
                }
            },
        )),
    ];

    let persistence_file = data_dir.join("felrax.ron");

    let mut native_options = eframe::NativeOptions::default();
    native_options.android_app = Some(app.clone());
    native_options.persist_window = true;
    native_options.persistence_path = Some(persistence_file);

    match &mut native_options.wgpu_options.wgpu_setup {
        WgpuSetup::CreateNew(create_new) => {
            // Android should use GLES/GL backend here.
            create_new.instance_descriptor.backends = Backends::GL;
        }
        WgpuSetup::Existing(_) => {}
    }

    let platform_context = platform.context.clone();
    let tile_cache_dir_for_app = tile_cache_dir.clone();
    let app_for_builder = app.clone();

    let mut dispatcher = Some(platform.dispatcher);

    InitBuilder::new(map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_handlers(handlers)
        .with_app_name("Felrax")
        .with_app_builder(move |map_state, cc| {
            let dispatcher = dispatcher
                .take()
                .expect("App builder called more than once");

            let ime_context: Option<AndroidImeContext> = (|| {
                let vm: JavaVM = unsafe {
                    JavaVM::from_raw(
                        app_for_builder.vm_as_ptr() as *mut *const jni::sys::JNIInvokeInterface_
                    )
                    .ok()?
                };

                let mut env = vm.attach_current_thread().ok()?;

                let activity_obj =
                    unsafe { JObject::from_raw(app_for_builder.activity_as_ptr() as *mut _) };

                AndroidImeContext::new(&mut env, &activity_obj).ok()
            })();

            if let Some(ctx) = ime_context {
                felrax_core::android_ime::init_global(
                    ctx,
                    EguiImeHandler::new(cc.egui_ctx.clone()),
                );
            }

            Box::new(FelraxUi::new(
                map_state,
                dispatcher,
                platform_context.clone(),
                cc,
                tile_cache_dir_for_app.clone(),
                menu_state.clone(),
            ))
        })
        .init()
        .expect("Couldn't create Android window");
}
