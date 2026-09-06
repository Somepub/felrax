use crate::sdk::FelraxSdk;
use serde_json::Value;
use std::{path::PathBuf, sync::Arc, time::Duration};
use tauri::{Manager, Runtime, State};

struct FelraxRuntime {
    sdk: FelraxSdk,
}

struct HostedRuntimeConfig {
    data_dir: PathBuf,
    endpoint: String,
    namespace: String,
    gps: bool,
    protocol: u32,
}

impl HostedRuntimeConfig {
    fn from_app<R: Runtime>(app: &tauri::App<R>) -> Result<Self, String> {
        let data_dir = std::env::var_os("FELRAX_DATA_DIR")
            .map(PathBuf::from)
            .map(Ok)
            .unwrap_or_else(|| {
                app.path()
                    .app_local_data_dir()
                    .map_err(|error| error.to_string())
            })?;
        let endpoint = std::env::var("FELRAX_SERVER_URL")
            .unwrap_or_else(|_| "http://212.227.39.208:8080".to_owned());
        let namespace =
            std::env::var("FELRAX_IPC_NAMESPACE").unwrap_or_else(|_| "tauri".to_owned());
        let gps = std::env::var("FELRAX_GPS")
            .ok()
            .and_then(|value| value.parse::<bool>().ok())
            .unwrap_or(true);
        let protocol = std::env::var("FELRAX_GROUP_PROTOCOL")
            .ok()
            .map(|value| value.parse::<u32>().map_err(|error| error.to_string()))
            .transpose()?
            .unwrap_or(1);
        if protocol > 2 {
            return Err(format!("unsupported Felrax group protocol code {protocol}"));
        }
        Ok(Self {
            data_dir,
            endpoint,
            namespace,
            gps,
            protocol,
        })
    }
}

impl FelraxRuntime {
    fn start(config: HostedRuntimeConfig) -> Result<Self, String> {
        log::info!(
            "Starting Felrax Tauri host data_dir={} endpoint={} namespace={} gps={} protocol={}",
            config.data_dir.display(),
            config.endpoint,
            config.namespace,
            config.gps,
            config.protocol,
        );
        let sdk = FelraxSdk::open_with_options(
            &config.data_dir,
            &config.namespace,
            config.gps,
            config.protocol,
        )?;
        sdk.attach_rest_transport(&config.endpoint)?;
        Ok(Self { sdk })
    }

    fn register_web_ui(&self, id: &str, capabilities: &[String]) -> Result<(), String> {
        self.sdk.register_web_ui(id, capabilities)
    }

    fn request(&self, request: &[u8]) -> Result<Vec<u8>, String> {
        self.sdk.request(request)
    }

    fn wait_event(&self, session_id: u64, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        self.sdk.wait_event(session_id, timeout)
    }

    fn power_snapshot(&self) -> Result<Value, String> {
        self.sdk.power_snapshot()
    }
}

struct AppState {
    runtime: Arc<FelraxRuntime>,
}

#[tauri::command]
fn power_snapshot(state: State<'_, AppState>) -> Result<Value, String> {
    state.runtime.power_snapshot()
}

#[tauri::command]
fn plugin_request(request_json: String, state: State<'_, AppState>) -> Result<String, String> {
    if let Ok(request) = serde_json::from_str::<Value>(&request_json)
        && request.get("type").and_then(Value::as_str) == Some("connect")
        && let Some(id) = request.get("pluginId").and_then(Value::as_str)
    {
        let capabilities = request
            .get("capabilities")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        state.runtime.register_web_ui(id, &capabilities)?;
    }
    let response = state.runtime.request(request_json.as_bytes())?;
    String::from_utf8(response).map_err(|error| error.to_string())
}

#[tauri::command]
async fn wait_plugin_event(
    session_id: u64,
    timeout_ms: u64,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let runtime = state.runtime.clone();
    tauri::async_runtime::spawn_blocking(move || {
        runtime
            .wait_event(session_id, Duration::from_millis(timeout_ms.min(5_000)))
            .and_then(|event| {
                event
                    .map(|event| String::from_utf8(event).map_err(|error| error.to_string()))
                    .transpose()
            })
    })
    .await
    .map_err(|error| error.to_string())?
}

pub fn configure<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        .setup(|app| {
            let config = HostedRuntimeConfig::from_app(app).map_err(std::io::Error::other)?;
            let runtime = FelraxRuntime::start(config).map_err(std::io::Error::other)?;
            app.manage(AppState {
                runtime: Arc::new(runtime),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            plugin_request,
            wait_plugin_event,
            power_snapshot
        ])
}
