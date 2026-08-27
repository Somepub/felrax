use felrax_tauri_runtime::{FelraxTauriConfig, configure};

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(
        "info,felrax=debug,felrax_core=debug,felrax_egui=debug,felrax_desktop_webview=debug",
    ))
    .init();
    configure(tauri::Builder::default(), FelraxTauriConfig::default())
        .run(tauri::generate_context!())
        .expect("Felrax Tauri host failed");
}
