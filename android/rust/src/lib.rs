#![cfg(target_os = "android")]
use android_activity::AndroidApp;

use egui_wgpu::WgpuSetup;
use felrax_ui::{create_click_handler, FelraxUi};
use galileo::control::UserEventHandler;
use galileo_egui::InitBuilder;
use log::LevelFilter;
use wgpu::Backends;

#[no_mangle]
pub fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(LevelFilter::Debug));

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

    /*let pli_clone = pli_manager.clone();
    let map_clone = std::sync::Arc::new(parking_lot::Mutex::new(map.clone()));
    let gps_clone = gps_manager.clone();

    tokio::spawn(async move {
        log::info!("Starting Android GPS tracking...");
        if let Err(e) = gps_clone.start_tracking_async(pli_clone, map_clone).await {
            log::error!("Failed to start GPS tracking on Android: {}", e);
        }
    });*/

    InitBuilder::new(map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_handlers([Box::new(handler) as Box<dyn UserEventHandler>])
        .with_app_builder(move |map_state, cc| {
            Box::new(FelraxUi::new_with_layers(
                map_state,
                cc,
                drawing_mode.clone(),
                draw_color.clone(),
                draw_size.clone(),
                current_layers.clone(),
            ))
        })
        .init()
        .expect("Couldn't create Android window");
}
