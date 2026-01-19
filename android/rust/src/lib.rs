#![cfg(target_os = "android")]
use android_activity::AndroidApp;

use egui_wgpu::WgpuSetup;
use felrax_core::gps::{GpsLocation, GpsManager};
use felrax_ui::{create_click_handler, FelraxUi, PliManager};
use galileo::control::UserEventHandler;
use galileo::Map;
use galileo_egui::InitBuilder;
use log::info;
use log::LevelFilter;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wgpu::Backends;

#[no_mangle]
pub fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(LevelFilter::Info));

    let (gps_tx, gps_rx) = mpsc::channel::<GpsLocation>();
    let pli_manager = Arc::new(parking_lot::RwLock::new(PliManager::new()));

    let (map, drawing_mode, draw_color, draw_size, current_layers, drawing_in_progress) =
        FelraxUi::create_initial_map_with_layers();

    let handler = create_click_handler(
        drawing_mode.clone(),
        draw_color.clone(),
        draw_size.clone(),
        current_layers.clone(),
        drawing_in_progress.clone(),
    );

    let mut native_options = eframe::NativeOptions::default();
    native_options.android_app = Some(app.clone());
    match &mut native_options.wgpu_options.wgpu_setup {
        WgpuSetup::CreateNew(create_new) => {
            create_new.instance_descriptor.backends = Backends::GL;
        }
        WgpuSetup::Existing(_) => {}
    }
    native_options.wgpu_options.present_mode = wgpu::PresentMode::Fifo;
    native_options.wgpu_options.desired_maximum_frame_latency = Some(1);

    let gps_manager = GpsManager::new();
    gps_manager.set_location_callback(move |location: GpsLocation| {
        let _ = gps_tx.send(location);
    });
    gps_manager
        .start_location_updates(&app)
        .expect("Failed to start GPS");

    InitBuilder::new(map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_handlers([Box::new(handler) as Box<dyn UserEventHandler>])
        .with_app_builder(move |mut map_state, cc| {
            Box::new(FelraxUi::new_with_layers(
                map_state,
                cc,
                drawing_mode.clone(),
                draw_color.clone(),
                draw_size.clone(),
                current_layers.clone(),
                gps_rx,
                pli_manager.clone(),
            ))
        })
        .init()
        .expect("Couldn't create Android window");
}
