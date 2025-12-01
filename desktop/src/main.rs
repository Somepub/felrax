use maplibre::render::settings::WgpuSettings;
use std::path::PathBuf;

fn main() {
    env_logger::Builder::from_default_env()
        .filter_level(log::LevelFilter::Info)
        .init();

    log::info!("===========================================");
    log::info!(" Felrax - Maplibre + egui UI");
    log::info!("===========================================");

    log::info!("Starting Felrax with integrated egui overlay...");

    felrax_winit::run_headed_map_with_ui(
        Some(PathBuf::from("./maplibre-cache")),
        felrax_winit::WinitMapWindowConfig::new("Felrax Map Viewer".to_string()),
        WgpuSettings {
            backends: Some(maplibre::render::settings::Backends::all()),
            ..WgpuSettings::default()
        },
    );

    log::info!("Application shutting down");
}
