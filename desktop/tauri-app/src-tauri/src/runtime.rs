use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use felrax_core::{
    network::{bus::NetworkBus, monitor::NetworkIngressSource},
    platform::{PlatformConfig, init_platform, plugins::PluginManager},
    plugin::{PluginHost, capability},
    runtime::{RuntimeHandle, RuntimeHost, RuntimeOptions},
};
use galileo::MapBuilder;
use parking_lot::Mutex;
use serde::Deserialize;
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use sysinfo::{Pid, ProcessesToUpdate, System};
use tauri::{Manager as _, Runtime, State};

struct FelraxRuntime {
    runtime: RuntimeHandle,
    plugins: Arc<PluginHost>,
    _transport: RestHostTransport,
}

impl FelraxRuntime {
    fn start(data_dir: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&data_dir).map_err(|error| error.to_string())?;
        PluginManager::init()?;
        let platform = init_platform(
            data_dir,
            PlatformConfig {
                gps: true,
                defer_gps_start: false,
                ipc: true,
                discovery: true,
                ipc_namespace: "tauri".to_owned(),
            },
        )?;
        let plugins = platform.context.plugins.clone();
        plugins.register_trusted_web_plugin(
            "felrax.internal.webview",
            capability::ALL.iter().map(|value| (*value).to_owned()),
        );
        let map = MapBuilder::default()
            .with_latlon(59.437, 24.7536)
            .with_z_level(8)
            .build();
        let runtime = RuntimeHost::start(RuntimeOptions::desktop(), platform, map)?;
        let transport = RestHostTransport::start(runtime.context().network.clone())?;
        Ok(Self {
            runtime,
            plugins,
            _transport: transport,
        })
    }

    fn register_web_ui(&self, id: &str, capabilities: &[String]) {
        self.plugins
            .register_trusted_web_plugin(id, capabilities.to_owned());
    }

    fn request(&self, request: &[u8]) -> Vec<u8> {
        self.plugins.handle_json(request)
    }

    fn wait_event(&self, session_id: u64, timeout: Duration) -> Option<Vec<u8>> {
        self.plugins.wait_json(session_id, timeout)
    }
}

impl Drop for FelraxRuntime {
    fn drop(&mut self) {
        self.runtime.stop();
    }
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
    fn start(network: Arc<NetworkBus>) -> Result<Self, String> {
        let endpoint = std::env::var("FELRAX_SERVER_URL")
            .unwrap_or_else(|_| "http://212.227.39.208:8080".to_owned())
            .trim_end_matches('/')
            .to_owned();
        if !(endpoint.starts_with("http://") || endpoint.starts_with("https://")) {
            return Err(format!("invalid Felrax REST server URL: {endpoint}"));
        }
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(35))
            .build()
            .map_err(|error| error.to_string())?;
        let active = Arc::new(AtomicBool::new(true));
        let transport_id = 90_001;
        let outbound = network.register_transport(transport_id);
        let sent = Arc::new(Mutex::new(EnvelopeIds::default()));
        spawn_sender(
            network.clone(),
            outbound,
            client.clone(),
            endpoint.clone(),
            active.clone(),
            sent.clone(),
        );
        spawn_receiver(
            network,
            transport_id,
            client,
            endpoint,
            active.clone(),
            sent,
        );
        Ok(Self { active })
    }
}

impl Drop for RestHostTransport {
    fn drop(&mut self) {
        self.active.store(false, Ordering::SeqCst);
    }
}

fn spawn_sender(
    network: Arc<NetworkBus>,
    outbound: crossbeam_channel::Receiver<Vec<u8>>,
    client: reqwest::blocking::Client,
    endpoint: String,
    active: Arc<AtomicBool>,
    sent: Arc<Mutex<EnvelopeIds>>,
) {
    thread::Builder::new()
        .name("felrax-tauri-rest-tx".to_owned())
        .spawn(move || {
            while active.load(Ordering::SeqCst) {
                let Ok(bytes) = outbound.recv_timeout(Duration::from_secs(1)) else {
                    continue;
                };
                sent.lock().insert(bytes.clone());
                while active.load(Ordering::SeqCst) {
                    match client
                        .post(format!("{endpoint}/v1/envelopes"))
                        .header("content-type", "application/x-protobuf")
                        .body(bytes.clone())
                        .send()
                        .and_then(reqwest::blocking::Response::error_for_status)
                    {
                        Ok(_) => break,
                        Err(error) => {
                            log::debug!("Tauri REST send unavailable: {error}");
                            thread::sleep(Duration::from_secs(1));
                        }
                    }
                }
            }
            network.unregister_transport(90_001);
        })
        .expect("start Tauri REST sender");
}

fn spawn_receiver(
    network: Arc<NetworkBus>,
    transport_id: u64,
    client: reqwest::blocking::Client,
    endpoint: String,
    active: Arc<AtomicBool>,
    sent: Arc<Mutex<EnvelopeIds>>,
) {
    thread::Builder::new()
        .name("felrax-tauri-rest-rx".to_owned())
        .spawn(move || {
            let mut cursor = 0_u64;
            let mut history = true;
            while active.load(Ordering::SeqCst) {
                let route = if history { "v1/envelopes" } else { "v1/live" };
                let page = client
                    .get(format!("{endpoint}/{route}"))
                    .query(&[
                        ("afterCursor", cursor.to_string()),
                        ("limit", "1000".to_owned()),
                        ("maxBytes", "262144".to_owned()),
                        ("waitMs", "25000".to_owned()),
                    ])
                    .send()
                    .and_then(reqwest::blocking::Response::error_for_status)
                    .and_then(reqwest::blocking::Response::json::<FetchPage>);
                let Ok(page) = page else {
                    thread::sleep(Duration::from_secs(1));
                    continue;
                };
                for item in page.items {
                    cursor = cursor.max(item.cursor);
                    let Ok(bytes) = BASE64.decode(item.bytes) else {
                        continue;
                    };
                    if sent.lock().remove(&bytes) {
                        continue;
                    }
                    network.receive_bytes(
                        &bytes,
                        if history {
                            NetworkIngressSource::History
                        } else {
                            NetworkIngressSource::Stream
                        },
                    );
                }
                if history && (!page.has_more || cursor >= page.high_watermark) {
                    history = false;
                }
            }
            network.unregister_transport(transport_id);
        })
        .expect("start Tauri REST receiver");
}

#[derive(Default)]
struct EnvelopeIds {
    values: HashSet<Vec<u8>>,
    order: VecDeque<Vec<u8>>,
}

impl EnvelopeIds {
    fn insert(&mut self, value: Vec<u8>) {
        if self.values.insert(value.clone()) {
            self.order.push_back(value);
        }
        while self.order.len() > 4096 {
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

struct AppState {
    runtime: Arc<FelraxRuntime>,
}

static POWER_SYSTEM: std::sync::OnceLock<Mutex<System>> = std::sync::OnceLock::new();

#[tauri::command]
fn power_snapshot() -> serde_json::Value {
    let system = POWER_SYSTEM.get_or_init(|| Mutex::new(System::new()));
    let mut system = system.lock();
    let pid = Pid::from_u32(std::process::id());
    system.refresh_cpu_usage();
    system.refresh_memory();
    system.refresh_processes(ProcessesToUpdate::Some(&[pid]), false);
    let cpu = system
        .process(pid)
        .map(|process| process.cpu_usage().clamp(0.0, 100.0));
    let memory = system.process(pid).map(|process| process.memory());
    serde_json::json!({
        "cpuPercent": cpu,
        "memoryBytes": memory,
        "batteryPercent": felrax_core::platform::battery_percent(),
        "activity": felrax_core::platform::activity_state().label(),
    })
}

#[tauri::command]
fn plugin_request(request_json: String, state: State<'_, AppState>) -> Result<String, String> {
    if let Ok(request) = serde_json::from_str::<serde_json::Value>(&request_json)
        && request.get("type").and_then(serde_json::Value::as_str) == Some("connect")
        && let Some(id) = request.get("pluginId").and_then(serde_json::Value::as_str)
    {
        let capabilities = request
            .get("capabilities")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        state.runtime.register_web_ui(id, &capabilities);
    }
    String::from_utf8(state.runtime.request(request_json.as_bytes()))
        .map_err(|error| error.to_string())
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
            .map(|event| String::from_utf8(event).map_err(|error| error.to_string()))
            .transpose()
    })
    .await
    .map_err(|error| error.to_string())?
}

pub fn configure<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        .setup(|app| {
            let data_dir = std::env::var_os("FELRAX_DATA_DIR")
                .map(PathBuf::from)
                .map(Ok)
                .unwrap_or_else(|| app.path().app_local_data_dir())?;
            log::info!("Using Felrax Tauri data directory {}", data_dir.display());
            let runtime = FelraxRuntime::start(data_dir).map_err(std::io::Error::other)?;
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
