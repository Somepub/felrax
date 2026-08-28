use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde::Deserialize;
use std::{
    collections::{HashSet, VecDeque},
    ffi::{CStr, CString},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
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
        let sdk = Self { runtime };
        sdk.attach_host_transport("tauri-rest")?;
        Ok(sdk)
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

    fn attach_host_transport(&self, transport_id: &str) -> Result<(), String> {
        let transport_id = CString::new(transport_id).map_err(|_| "transport ID contains a NUL byte")?;
        if unsafe { felrax_sdk::felrax_runtime_attach_host_transport(self.runtime, transport_id.as_ptr()) } {
            Ok(())
        } else {
            Err(last_error())
        }
    }

    fn wait_outbound(&self, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        let mut data = std::ptr::null_mut();
        let mut len = 0usize;
        let result = unsafe {
            felrax_sdk::felrax_runtime_wait_outbound(
                self.runtime,
                timeout.as_millis().min(30_000) as u64,
                &mut data,
                &mut len,
            )
        };
        match result {
            0 => {
                let bytes = unsafe { std::slice::from_raw_parts(data, len).to_vec() };
                unsafe { felrax_sdk::felrax_free(data, len) };
                Ok(Some(bytes))
            }
            1 => Ok(None),
            _ => Err(last_error()),
        }
    }

    fn deliver_inbound(&self, envelope: &[u8], source: u32) -> Result<(), String> {
        if unsafe {
            felrax_sdk::felrax_runtime_deliver_inbound(
                self.runtime,
                envelope.as_ptr(),
                envelope.len(),
                source,
            )
        } {
            Ok(())
        } else {
            Err(last_error())
        }
    }

    fn set_transport_connected(&self, connected: bool, detail: &str) {
        let Ok(detail) = CString::new(detail) else { return; };
        unsafe {
            felrax_sdk::felrax_runtime_set_transport_connected(
                self.runtime,
                connected,
                detail.as_ptr(),
            );
        }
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
    _transport: RestHostTransport,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchPage {
    items: Vec<StoredEnvelope>,
    has_more: bool,
    high_watermark: u64,
}

#[derive(Deserialize)]
struct StoredEnvelope {
    cursor: u64,
    bytes: String,
}

struct RestHostTransport {
    active: Arc<AtomicBool>,
}

impl RestHostTransport {
    fn start(sdk: Arc<FelraxSdk>) -> Result<Self, String> {
        let endpoint = std::env::var("FELRAX_SERVER_URL")
            .unwrap_or_else(|_| "http://212.227.39.208:8080".to_owned())
            .trim_end_matches('/')
            .to_owned();
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(35))
            .build()
            .map_err(|error| error.to_string())?;
        let active = Arc::new(AtomicBool::new(true));
        let outbound = Arc::new(std::sync::Mutex::new(OutboundIds::default()));
        spawn_rest_sender(sdk.clone(), client.clone(), endpoint.clone(), active.clone(), outbound.clone());
        spawn_rest_receiver(sdk, client, endpoint, active.clone(), outbound);
        Ok(Self { active })
    }
}

impl Drop for RestHostTransport {
    fn drop(&mut self) {
        self.active.store(false, Ordering::SeqCst);
    }
}

fn spawn_rest_sender(sdk: Arc<FelraxSdk>, client: reqwest::blocking::Client, endpoint: String, active: Arc<AtomicBool>, outbound: Arc<std::sync::Mutex<OutboundIds>>) {
    thread::Builder::new()
        .name("felrax-tauri-rest-tx".to_owned())
        .spawn(move || {
            while active.load(Ordering::SeqCst) {
                let Ok(Some(bytes)) = sdk.wait_outbound(Duration::from_secs(1)) else { continue; };
                outbound.lock().expect("outbound IDs").insert(bytes.clone());
                loop {
                    let sent = client.post(format!("{endpoint}/v1/envelopes"))
                        .header("content-type", "application/x-protobuf")
                        .body(bytes.clone())
                        .send()
                        .and_then(reqwest::blocking::Response::error_for_status)
                        .is_ok();
                    sdk.set_transport_connected(sent, if sent { "REST ready" } else { "REST send unavailable" });
                    if sent || !active.load(Ordering::SeqCst) { break; }
                    thread::sleep(Duration::from_secs(1));
                }
            }
        })
        .expect("start Tauri REST sender");
}

fn spawn_rest_receiver(sdk: Arc<FelraxSdk>, client: reqwest::blocking::Client, endpoint: String, active: Arc<AtomicBool>, outbound: Arc<std::sync::Mutex<OutboundIds>>) {
    thread::Builder::new()
        .name("felrax-tauri-rest-rx".to_owned())
        .spawn(move || {
            let mut cursor = 0u64;
            let mut history = true;
            while active.load(Ordering::SeqCst) {
                let route = if history { "v1/envelopes" } else { "v1/live" };
                let page = client.get(format!("{endpoint}/{route}"))
                    .query(&[("afterCursor", cursor.to_string()), ("limit", "1000".to_owned()), ("maxBytes", "262144".to_owned()), ("waitMs", "25000".to_owned())])
                    .send()
                    .and_then(reqwest::blocking::Response::error_for_status)
                    .and_then(reqwest::blocking::Response::json::<FetchPage>);
                let Ok(page) = page else {
                    sdk.set_transport_connected(false, "REST receive unavailable");
                    thread::sleep(Duration::from_secs(1));
                    continue;
                };
                sdk.set_transport_connected(true, "REST ready");
                for item in page.items {
                    cursor = cursor.max(item.cursor);
                    let Ok(bytes) = BASE64.decode(item.bytes) else { continue; };
                    if outbound.lock().expect("outbound IDs").remove(&bytes) { continue; }
                    let _ = sdk.deliver_inbound(&bytes, if history { 1 } else { 0 });
                }
                if history && (!page.has_more || cursor >= page.high_watermark) { history = false; }
            }
        })
        .expect("start Tauri REST receiver");
}

#[derive(Default)]
struct OutboundIds {
    values: HashSet<Vec<u8>>,
    order: VecDeque<Vec<u8>>,
}

impl OutboundIds {
    fn insert(&mut self, value: Vec<u8>) {
        if self.values.insert(value.clone()) {
            self.order.push_back(value);
        }
        while self.order.len() > 4_096 {
            if let Some(value) = self.order.pop_front() {
                self.values.remove(&value);
            }
        }
    }

    fn remove(&mut self, value: &[u8]) -> bool {
        if !self.values.remove(value) {
            return false;
        }
        if let Some(index) = self.order.iter().position(|item| item == value) {
            self.order.remove(index);
        }
        true
    }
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
            let sdk = Arc::new(FelraxSdk::start(data_dir).map_err(std::io::Error::other)?);
            app.manage(AppState {
                _transport: RestHostTransport::start(sdk.clone()).map_err(std::io::Error::other)?,
                sdk,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![plugin_request, wait_plugin_event])
}
