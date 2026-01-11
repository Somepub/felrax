#![cfg(target_os = "android")]

use android_activity::AndroidApp;
use android_logger::Config;
use galileo_egui::InitBuilder;
use log::LevelFilter;
use winit::platform::android::EventLoopBuilderExtAndroid;

use atak_ui::FelraxUi; // your app type

#[no_mangle]
pub fn android_main(app: AndroidApp) {
    // Android-friendly logging; disable InitBuilder’s env_logger to avoid stdout logging
    android_logger::init_once(Config::default().with_max_level(LevelFilter::Info));
    log::info!("Starting Felrax (egui + galileo_egui) on Android");

    let map = FelraxUi::create_initial_map();

    // Tell winit to use the Android activity when building the event loop
    let mut native_options = eframe::NativeOptions::default();
    native_options.event_loop_builder = Some(Box::new(move |builder| {
        builder.with_android_app(app.clone());
    }));

    InitBuilder::new(map)
        .with_native_options(native_options)
        .with_logging(false) // skip env_logger on Android
        .with_app_builder(|map_state, cc| Box::new(FelraxUi::new(map_state, cc)))
        .init()
        .expect("Couldn't create Android window");
}
