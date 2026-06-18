#![cfg(target_os = "android")]
use android_activity::AndroidApp;

use egui_wgpu::WgpuSetup;
use felrax_core::android_ime::{AndroidImeContext, AndroidImeEditableHandler};
use felrax_core::util::jni::init_activity_jni;
use felrax_core::{
    device::Device,
    gps::{GpsLocation, GpsManager},
    map::{
        drawing::create_draw_handler, marker::create_marker_handler,
        milgraphic::create_graphic_handler, pli::BubbleClickHandler, SelfPlacedHandle,
    },
    plugin::{discover::android::init_discovery_from_app, init_host_bus},
};
use felrax_egui::{util::selection::create_selection_handler, FelraxUi};
use galileo::{
    control::UserEventHandler, layer::raster_tile_layer::RasterTileLayerBuilder, MapBuilder,
};
use galileo_egui::InitBuilder;
use jni::objects::JObject;
use jni::JavaVM;
use log::LevelFilter;
use std::sync::mpsc;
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

    init_discovery_from_app(&app);
    init_activity_jni(&app);
    let data_dir = app.internal_data_path().unwrap();
    let device = Device::new(&data_dir);
    let plugin_bus = init_host_bus(&device);

    let (gps_tx, gps_rx) = mpsc::channel::<GpsLocation>();

    let tile_cache_dir = data_dir.join("tile_cache");
    std::fs::create_dir_all(&tile_cache_dir).expect("Failed to create tile cache dir");

    let _ = felrax_core::text::init_text_service();

    let mut raster_layer = RasterTileLayerBuilder::new_osm()
        .with_file_cache_checked(&tile_cache_dir.clone())
        .build()
        .expect("failed to create layer");
    raster_layer.set_fade_in_duration(web_time::Duration::ZERO);

    let init_map = MapBuilder::default()
        .with_latlon(59.437, 24.7536)
        .with_z_level(8)
        .with_layer(raster_layer)
        .build();

    let (map, overlay_state, menu_state) = FelraxUi::create_initial_map_with_layers(init_map);
    let (draw_meta, marker_meta, drawing_in_progress, layer_manager, graphic_meta) = {
        let overlay = overlay_state.read();
        (
            overlay.draw_meta.clone(),
            overlay.marker_meta.clone(),
            overlay.drawing_in_progress.clone(),
            overlay.layer_manager.clone(),
            overlay.graphic_meta.clone(),
        )
    };

    let self_placed: SelfPlacedHandle =
        std::sync::Arc::new(parking_lot::RwLock::new(std::collections::HashMap::new()));

    let draw_handler = create_draw_handler(
        draw_meta,
        drawing_in_progress,
        layer_manager.clone(),
        Some(plugin_bus.clone()),
    );
    let marker_handler = create_marker_handler(
        marker_meta,
        layer_manager.clone(),
        Some(plugin_bus.clone()),
        Some(self_placed.clone()),
    );
    let graphic_handler = create_graphic_handler(graphic_meta, layer_manager.clone());
    let feature_action_handler =
        create_selection_handler(menu_state.clone(), overlay_state.clone());

    let persistence_file = data_dir.join("felrax.ron");
    let mut native_options = eframe::NativeOptions::default();
    native_options.android_app = Some(app.clone());
    native_options.persist_window = true;
    native_options.persistence_path = Some(persistence_file.into());
    match &mut native_options.wgpu_options.wgpu_setup {
        WgpuSetup::CreateNew(create_new) => {
            create_new.instance_descriptor.backends = Backends::GL;
        }
        WgpuSetup::Existing(_) => {}
    }

    InitBuilder::new(map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_handlers([
            Box::new(draw_handler) as Box<dyn UserEventHandler>,
            Box::new(marker_handler) as Box<dyn UserEventHandler>,
            Box::new(graphic_handler) as Box<dyn UserEventHandler>,
            Box::new(feature_action_handler) as Box<dyn UserEventHandler>,
            Box::new(BubbleClickHandler {
                overlay: overlay_state.clone(),
            }),
        ])
        .with_app_builder(move |map_state, cc| {
            let repaint_ctx = cc.egui_ctx.clone();
            let gps_manager = GpsManager::new();

            gps_manager.set_location_callback({
                let repaint_ctx = repaint_ctx.clone();
                move |location: GpsLocation| {
                    let _ = gps_tx.send(location);
                    repaint_ctx.request_repaint();
                }
            });

            {
                use felrax_core::device::LocationSource;
                use felrax_core::gps::android::apply_settings;

                let interval_ms = device
                    .reporting_rate
                    .interval_seconds(device.manual_interval_seconds)
                    as i64
                    * 1000;

                let source = match device.location_source {
                    LocationSource::Auto => 0,
                    LocationSource::GpsOnly => 1,
                    LocationSource::NetworkOnly => 2,
                };

                apply_settings(device.location_enabled, interval_ms, source);
            }

            gps_manager
                .start_location_updates(&app)
                .expect("Failed to start GPS");

            plugin_bus.set_wake_hook({
                let ctx = cc.egui_ctx.clone();
                let waker = app.create_waker();
                move || {
                    ctx.request_repaint();
                    waker.wake();
                }
            });

            let ime_context: Option<AndroidImeContext> = (|| {
                let vm: JavaVM = unsafe {
                    JavaVM::from_raw(app.vm_as_ptr() as *mut *const jni::sys::JNIInvokeInterface_)
                        .ok()?
                };
                let mut env = vm.attach_current_thread().ok()?;
                let activity_obj = unsafe { JObject::from_raw(app.activity_as_ptr() as *mut _) };
                AndroidImeContext::new(&mut env, &activity_obj).ok()
            })();

            if let Some(ctx) = ime_context.clone() {
                felrax_core::android_ime::init_global(
                    ctx,
                    EguiImeHandler::new(cc.egui_ctx.clone()),
                );
            }

            Box::new(FelraxUi::new(
                map_state,
                cc,
                gps_rx,
                tile_cache_dir.clone(),
                overlay_state.clone(),
                menu_state.clone(),
                device.clone(),
                Some(plugin_bus.clone()),
                self_placed.clone(),
            ))
        })
        .init()
        .expect("Couldn't create Android window");

    std::process::exit(0);
}
