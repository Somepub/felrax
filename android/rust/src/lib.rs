#![cfg(target_os = "android")]
use android_activity::AndroidApp;

use atak_ui::FelraxUi;
use egui_wgpu::WgpuSetup;
use galileo_egui::InitBuilder;
use log::LevelFilter;
use wgpu::Backends;

#[no_mangle]
pub fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(LevelFilter::Trace));
    std::env::set_var("RUST_LOG", "wgpu_core=debug,wgpu_hal=debug,egui_wgpu=debug");

    //log::info!("Starting Felrax (egui + galileo_egui) on Android");

    let map = FelraxUi::create_initial_map();

    let mut native_options = eframe::NativeOptions::default();
    native_options.android_app = Some(app.clone());
    match &mut native_options.wgpu_options.wgpu_setup {
        WgpuSetup::CreateNew(create_new) => {
            create_new.instance_descriptor.backends = Backends::GL;
        }
        WgpuSetup::Existing(_) => {
            //log::error!("WgpuSetup::Existing in use; cannot force Backends::GL here");
        }
    }
    native_options.wgpu_options.present_mode = wgpu::PresentMode::Fifo;
    native_options.wgpu_options.desired_maximum_frame_latency = Some(1);

    InitBuilder::new(map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_app_builder(|map_state, cc| Box::new(FelraxUi::new(map_state, cc)))
        .init()
        .expect("Couldn't create Android window");
}
