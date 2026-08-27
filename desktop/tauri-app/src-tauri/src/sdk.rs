use std::{
    ffi::{CStr, CString},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tauri::{Manager as _, Runtime, State};

#[allow(dead_code, non_upper_case_globals, non_camel_case_types, non_snake_case)]
mod felrax_sdk {
    include!(concat!(env!("OUT_DIR"), "/felrax_sdk.rs"));
}

struct FelraxSdk {
    runtime: *mut felrax_sdk::FelraxRuntime,
}

unsafe impl Send for FelraxSdk {}
unsafe impl Sync for FelraxSdk {}

impl FelraxSdk {
    fn start(data_dir: PathBuf) -> Result<Self, String> {
        let data_dir = CString::new(data_dir.to_string_lossy().as_bytes())
            .map_err(|_| "Felrax data path contains a NUL byte".to_owned())?;
        let namespace = CString::new("webview").expect("static namespace");
        let runtime = unsafe {
            felrax_sdk::felrax_runtime_start(data_dir.as_ptr(), namespace.as_ptr(), true)
        };
        if runtime.is_null() {
            return Err(last_error());
        }
        Ok(Self { runtime })
    }

    fn register_web_ui(
        &self,
        web_ui_id: &str,
        capabilities: &[String],
    ) -> Result<(), String> {
        let web_ui_id = CString::new(web_ui_id).map_err(|_| "Web UI ID contains a NUL byte")?;
        let capabilities = serde_json::to_string(capabilities).map_err(|error| error.to_string())?;
        let capabilities = CString::new(capabilities).map_err(|_| "capabilities contain a NUL byte")?;
        if unsafe {
            felrax_sdk::felrax_runtime_register_web_ui(
                self.runtime,
                web_ui_id.as_ptr(),
                capabilities.as_ptr(),
            )
        } {
            Ok(())
        } else {
            Err(last_error())
        }
    }

    fn request(&self, request: &[u8]) -> Result<Vec<u8>, String> {
        let response = unsafe {
            felrax_sdk::felrax_runtime_request(self.runtime, request.as_ptr(), request.len())
        };
        take_buffer(response)
    }

    fn wait_event(&self, session_id: u64, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        let response = unsafe {
            felrax_sdk::felrax_runtime_wait_event(
                self.runtime,
                session_id,
                timeout.as_millis().min(30_000) as u64,
            )
        };
        if response.data.is_null() {
            return Ok(None);
        }
        take_buffer(response).map(Some)
    }
}

impl Drop for FelraxSdk {
    fn drop(&mut self) {
        if !self.runtime.is_null() {
            unsafe { felrax_sdk::felrax_runtime_stop(self.runtime) };
            self.runtime = std::ptr::null_mut();
        }
    }
}

fn take_buffer(buffer: felrax_sdk::FelraxBuffer) -> Result<Vec<u8>, String> {
    if buffer.data.is_null() {
        return Err(last_error());
    }
    let bytes = unsafe { std::slice::from_raw_parts(buffer.data, buffer.len).to_vec() };
    unsafe { felrax_sdk::felrax_buffer_free(buffer) };
    Ok(bytes)
}

fn last_error() -> String {
    let error = unsafe { felrax_sdk::felrax_runtime_last_error() };
    if error.is_null() {
        return "Felrax SDK returned an unknown error".to_owned();
    }
    unsafe { CStr::from_ptr(error) }
        .to_string_lossy()
        .into_owned()
}

struct AppState {
    sdk: Arc<FelraxSdk>,
}

#[tauri::command]
fn plugin_request(request_json: String, state: State<'_, AppState>) -> Result<String, String> {
    if let Ok(request) = serde_json::from_str::<serde_json::Value>(&request_json)
        && request.get("type").and_then(serde_json::Value::as_str) == Some("connect")
        && let Some(web_ui_id) = request.get("pluginId").and_then(serde_json::Value::as_str)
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
            .sdk
            .register_web_ui(web_ui_id, &capabilities)?;
    }
    let response = state.sdk.request(request_json.as_bytes())?;
    String::from_utf8(response).map_err(|error| error.to_string())
}

#[tauri::command]
async fn wait_plugin_event(
    session_id: u64,
    timeout_ms: u64,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let sdk = state.sdk.clone();
    let timeout = Duration::from_millis(timeout_ms.min(5_000));
    tauri::async_runtime::spawn_blocking(move || {
        sdk.wait_event(session_id, timeout)
            .and_then(|event| event.map(String::from_utf8).transpose().map_err(|error| error.to_string()))
    })
    .await
    .map_err(|error| error.to_string())?
}

pub fn configure<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        .setup(|app| {
            let data_dir = app.path().app_local_data_dir()?;
            log::info!("Using Felrax SDK data directory {}", data_dir.display());
            app.manage(AppState {
                sdk: Arc::new(FelraxSdk::start(data_dir).map_err(std::io::Error::other)?),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![plugin_request, wait_plugin_event])
}
