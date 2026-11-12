//! Application entry point for the Tauri app sample.

use felrax_tauri_plugin::{Builder as FelraxPlugin, FelraxAppExt, GroupProtocol};
use std::{sync::Mutex, time::Instant};
use tauri::{AppHandle, Manager, State};

struct NativeDemoState {
    started: Instant,
    panel: Mutex<String>,
}

#[tauri::command]
fn set_web_panel(
    app: AppHandle,
    panel: String,
    state: State<'_, NativeDemoState>,
) -> Result<(), String> {
    app.felrax()
        .map_err(|error| error.to_string())?
        .set_visible(panel == "map");
    let mut current = state
        .panel
        .lock()
        .map_err(|_| "panel state poisoned".to_owned())?;
    *current = panel;
    Ok(())
}

#[tauri::command]
fn native_runtime_status(
    app: AppHandle,
    state: State<'_, NativeDemoState>,
) -> Result<serde_json::Value, String> {
    let panel = state
        .panel
        .lock()
        .map_err(|_| "panel state poisoned".to_owned())?
        .clone();
    let felrax = app.felrax().map_err(|error| error.to_string())?;
    let power = felrax.power_snapshot().map_err(|error| error.to_string())?;
    Ok(serde_json::json!({
        "panel": panel,
        "visible": felrax.is_visible(),
        "uptimeSeconds": state.started.elapsed().as_secs(),
        "power": power,
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tauri::Builder::default()
        .setup(|app| {
            let endpoint = std::env::var("FELRAX_SERVER_URL")
                .unwrap_or_else(|_| "http://212.227.39.208:8080".to_owned());
            let mut plugin = FelraxPlugin::new()
                .window("main")
                .top_inset(64.0)
                .gps(true)
                .default_protocol(GroupProtocol::StaticGroupKey)
                .rest_transport(endpoint);
            if let Some(data_dir) = std::env::var_os("FELRAX_DATA_DIR") {
                plugin = plugin.data_dir(data_dir);
            }
            if let Ok(namespace) = std::env::var("FELRAX_IPC_NAMESPACE") {
                plugin = plugin.namespace(namespace);
            }
            plugin.install(app).map_err(std::io::Error::other)?;
            app.manage(NativeDemoState {
                started: Instant::now(),
                panel: Mutex::new("map".to_owned()),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            set_web_panel,
            native_runtime_status
        ])
        .run(tauri::generate_context!())?;
    Ok(())
}
