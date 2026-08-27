use felrax_core::plugin::PluginHost;
use felrax_desktop_sdk::{DesktopRuntime, DesktopRuntimeConfig, DesktopTransport, RestTransport};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tauri::{Manager as _, Runtime, State};

pub struct FelraxTauriConfig {
    pub data_dir: Option<PathBuf>,
    pub ipc_namespace: String,
    pub gps: bool,
    pub transport: Option<Box<dyn DesktopTransport>>,
}

impl Default for FelraxTauriConfig {
    fn default() -> Self {
        Self {
            data_dir: None,
            ipc_namespace: "webview".to_owned(),
            gps: true,
            transport: Some(Box::new(
                RestTransport::new(
                    std::env::var("FELRAX_SERVER_URL")
                        .unwrap_or_else(|_| "http://212.227.39.208:8080".to_owned()),
                )
                .expect("default Felrax REST URL must be valid"),
            )),
        }
    }
}

struct AppState {
    runtime: DesktopRuntime,
    plugins: Arc<PluginHost>,
}

#[tauri::command]
fn plugin_request(request_json: String, state: State<'_, AppState>) -> Result<String, String> {
    if let Ok(request) = serde_json::from_str::<serde_json::Value>(&request_json)
        && request.get("type").and_then(serde_json::Value::as_str) == Some("connect")
        && let Some(plugin_id) = request.get("pluginId").and_then(serde_json::Value::as_str)
    {
        let capabilities = request
            .get("capabilities")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        state
            .runtime
            .register_javascript_plugin(plugin_id.to_owned(), capabilities);
    }
    let response = state.plugins.handle_json(request_json.as_bytes());
    String::from_utf8(response).map_err(|error| error.to_string())
}

#[tauri::command]
async fn wait_plugin_event(
    session_id: u64,
    timeout_ms: u64,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let timeout = Duration::from_millis(timeout_ms.min(5_000));
    let plugins = state.plugins.clone();
    tauri::async_runtime::spawn_blocking(move || {
        plugins
            .wait_json(session_id, timeout)
            .map(String::from_utf8)
            .transpose()
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

pub fn configure<R: Runtime>(
    builder: tauri::Builder<R>,
    config: FelraxTauriConfig,
) -> tauri::Builder<R> {
    builder
        .setup(move |app| {
            let data_dir = match &config.data_dir {
                Some(path) => path.clone(),
                None => app.path().app_local_data_dir()?,
            };
            log::info!("Using Felrax Tauri data directory {}", data_dir.display());
            let runtime = DesktopRuntime::start(DesktopRuntimeConfig {
                data_dir,
                ipc_namespace: config.ipc_namespace.clone(),
                gps: config.gps,
                transport: config.transport,
            })
            .map_err(std::io::Error::other)?;
            let plugins = runtime.plugins().clone();
            app.manage(AppState { runtime, plugins });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![plugin_request, wait_plugin_event])
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed)
                && let Some(state) = window.try_state::<AppState>()
            {
                state.runtime.stop();
            }
        })
}
