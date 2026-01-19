#![cfg(target_os = "android")]
use android_activity::AndroidApp;

use egui_wgpu::WgpuSetup;
use felrax_core::gps::{GpsLocation, GpsManager};
use felrax_ui::{create_click_handler, FelraxUi, PliManager};
use galileo::control::UserEventHandler;
use galileo::Map;
use galileo_egui::InitBuilder;
use log::LevelFilter;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use wgpu::Backends;

struct GpsHandler {
    gps_rx: mpsc::Receiver<GpsLocation>,
    pli_manager: Arc<Mutex<PliManager>>,
}

impl UserEventHandler for GpsHandler {
    fn handle(
        &self,
        _event: &galileo::control::UserEvent,
        map: &mut galileo::Map,
    ) -> galileo::control::EventPropagation {
        let mut updated = false;

        while let Ok(location) = self.gps_rx.try_recv() {
            let mut pli_manager = self.pli_manager.lock().unwrap();
            pli_manager.update_my_position(map, location.latitude, location.longitude);
            updated = true;
        }

        if updated {
            map.redraw();
        }

        galileo::control::EventPropagation::Propagate
    }
}

#[no_mangle]
pub fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(LevelFilter::Debug));

    let (gps_tx, gps_rx) = mpsc::channel::<GpsLocation>();
    let pli_manager = Arc::new(Mutex::new(PliManager::new()));
    let gps_manager = GpsManager::new();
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

    gps_manager.set_location_callback(move |location: GpsLocation| {
        let _ = gps_tx.send(location);
    });
    gps_manager
        .start_location_updates(&app)
        .expect("Failed to start GPS");

    InitBuilder::new(map)
        .with_native_options(native_options)
        .with_logging(false)
        .with_handlers([
            Box::new(handler) as Box<dyn UserEventHandler>,
            Box::new(GpsHandler {
                gps_rx,
                pli_manager: pli_manager.clone(),
            }) as Box<dyn UserEventHandler>,
        ])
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
