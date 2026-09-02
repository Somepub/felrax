mod sdk;
mod runtime;

use runtime::configure;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(
        "info,felrax=debug,felrax_core=debug,felrax_egui=debug,felrax_desktop_webview=debug,galileo=debug",
    ))
    .init();
    configure(tauri::Builder::default())
        .run(tauri::generate_context!())
        .map_err(|error| format!("Felrax Tauri host failed: {error}"))?;
    Ok(())
}
