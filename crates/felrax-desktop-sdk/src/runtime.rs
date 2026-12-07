//! Runtime lifecycle and access for the desktop SDK.

use felrax_core::platform::{activity_state, battery_percent};
use felrax_core::time::now_ts;

use crate::{
    DesktopTransport, DesktopTransportStatus, FELRAX_ERR, FELRAX_NO_MSG, FELRAX_OK, HostTransport,
    HostTransportHandle, transport::DesktopTransportBinding,
};
use crossbeam_channel::Receiver;
use felrax_core::network::monitor::NetworkIngressSource;
use felrax_core::{
    group::GroupProtocol,
    notifications::NotificationEvent,
    platform::{init_platform_for_desktop_sdk, plugins::PluginManager},
    plugin::PluginHost,
    profile::DEVICE_AUTH_SECONDS,
    runtime::{RuntimeHandle, RuntimeHost, RuntimeOptions},
};
use galileo::{
    MapBuilder,
    layer::{data_provider::remove_parameters_modifier, raster_tile_layer::RasterTileLayerBuilder},
};
use parking_lot::Mutex;
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_char},
    path::PathBuf,
    ptr,
    sync::Arc,
    time::Duration,
};
use sysinfo::{Pid, ProcessesToUpdate, System};

static POWER_SYSTEM: std::sync::OnceLock<Mutex<Option<System>>> = std::sync::OnceLock::new();

fn hex_id(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn protocol_from_code(code: u32) -> Result<GroupProtocol, String> {
    // This desktop C boundary uses 2/3; core/protobuf GroupProtocol uses 1/2.
    // Keep callers tied to this API's mapping until the boundaries are unified.
    match code {
        2 => Ok(GroupProtocol::StaticGroupKey),
        3 => Ok(GroupProtocol::TransportOnly),
        _ => Err(format!("unsupported group protocol code {code}")),
    }
}

fn protocol_storage_namespace(protocol: GroupProtocol) -> &'static str {
    match protocol {
        GroupProtocol::StaticGroupKey => "static-group-key",
        GroupProtocol::TransportOnly => "transport-only",
    }
}

/// Inputs used to start a [`DesktopRuntime`].
pub struct DesktopRuntimeConfig {
    /// Directory where profile data and tile cache files are stored.
    pub data_dir: PathBuf,
    /// Namespace used to isolate local IPC endpoints.
    pub ipc_namespace: String,
    /// Whether to start the platform GPS provider.
    pub gps: bool,
    /// Optional transport started with the runtime.
    pub transport: Option<Box<dyn DesktopTransport>>,
    /// Protocol used for newly created groups.
    pub default_protocol: GroupProtocol,
}

/// Owns the Felrax runtime and the desktop host connections attached to it.
pub struct DesktopRuntime {
    runtime: RuntimeHandle,
    plugins: Arc<PluginHost>,
    data_dir: PathBuf,
    default_protocol: GroupProtocol,
    transport: Mutex<Option<DesktopTransportBinding>>,
    host_transport: Mutex<Option<HostTransportHandle>>,
    notification_rx: Receiver<NotificationEvent>,
}

impl DesktopRuntime {
    /// Return a handle for reading and updating the shared runtime state.
    pub fn runtime_handle(&self) -> RuntimeHandle {
        self.runtime.clone()
    }

    /// Return short-lived credentials for a host-managed Felrax server transport.
    pub fn server_credentials_json(&self) -> Result<Vec<u8>, String> {
        let profile = self.runtime.profile();
        let profile = profile.read();
        let expires_at = (now_ts().seconds.max(0) as u64).saturating_add(DEVICE_AUTH_SECONDS);
        let credentials = serde_json::json!({
            "groups": profile.groups.server_claims(),
            "deviceKey": hex_id(&profile.identity.signing_public_key()),
            "deviceAuth": hex_id(&profile.identity.device_auth(expires_at)),
        });
        serde_json::to_vec(&credentials).map_err(|error| error.to_string())
    }

    pub(crate) fn data_dir(&self) -> &PathBuf {
        &self.data_dir
    }

    /// Start Felrax services and initialize its profile, map, and configured transport.
    pub fn start(config: DesktopRuntimeConfig) -> Result<Self, String> {
        if !config.default_protocol.is_available() {
            return Err("selected Felrax group protocol is not compiled in".to_owned());
        }
        let data_dir = config
            .data_dir
            .join("protocols")
            .join(protocol_storage_namespace(config.default_protocol));
        std::fs::create_dir_all(&data_dir).map_err(|error| error.to_string())?;
        PluginManager::init()?;
        let platform = init_platform_for_desktop_sdk(
            data_dir.clone(),
            config.default_protocol,
            config.gps,
            config.ipc_namespace,
        )?;
        let plugins = platform.context.plugins.clone();
        let notification_rx = platform.context.notifications.subscribe();
        let tile_cache = data_dir.join("tile_cache");
        let tile_layer = RasterTileLayerBuilder::new_osm()
            .with_file_cache_modifier_checked(tile_cache, Box::new(remove_parameters_modifier))
            .build()
            .map_err(|error| format!("failed to create map tile layer: {error}"))?;
        let map = MapBuilder::default()
            .with_latlon(20.0, 0.0)
            .with_z_level(2)
            .with_layer(tile_layer)
            .build();
        let runtime = RuntimeHost::start(RuntimeOptions::desktop(), platform, map)?;
        let transport = config
            .transport
            .map(|transport| {
                DesktopTransportBinding::start(runtime.context().network.clone(), transport)
            })
            .transpose()?;
        Ok(Self {
            runtime,
            plugins,
            data_dir,
            default_protocol: config.default_protocol,
            transport: Mutex::new(transport),
            host_transport: Mutex::new(None),
            notification_rx,
        })
    }

    /// Register a trusted web UI and the capabilities it may request.
    pub fn register_web_ui(
        &self,
        web_ui_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = String>,
    ) {
        self.plugins
            .register_trusted_web_plugin(web_ui_id, capabilities);
    }

    /// Register a trusted native plugin and the capabilities it may request.
    pub fn register_plugin(
        &self,
        plugin_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = String>,
    ) {
        self.plugins
            .register_trusted_plugin(plugin_id, capabilities);
    }

    /// Handle one JSON command from a registered plugin.
    pub fn request(&self, request: &[u8]) -> Vec<u8> {
        self.plugins.handle_json(request)
    }

    /// Wait for a plugin event for at most `timeout`.
    pub fn wait_event(&self, session_id: u64, timeout: Duration) -> Option<Vec<u8>> {
        self.plugins.wait_json(session_id, timeout)
    }

    /// Wait for a runtime notification for at most `timeout`.
    pub fn wait_notification(&self, timeout: Duration) -> Option<NotificationEvent> {
        self.notification_rx.recv_timeout(timeout).ok()
    }

    /// Detach host transports and stop the runtime.
    pub fn stop(&self) {
        self.host_transport.lock().take();
        if let Some(transport) = self.transport.lock().take() {
            transport.stop();
        }
        self.runtime.stop();
    }

    /// Return the host used to register plugins and handle their requests.
    pub fn plugins(&self) -> &Arc<PluginHost> {
        &self.plugins
    }

    /// Return the protocol selected for groups created by this runtime.
    pub fn default_protocol(&self) -> GroupProtocol {
        self.default_protocol
    }

    /// Return connection state for the attached transport, if one is active.
    pub fn transport_status(&self) -> Option<DesktopTransportStatus> {
        self.transport
            .lock()
            .as_ref()
            .map(DesktopTransportBinding::status)
    }

    /// Attach a host transport, replacing and stopping the previous transport.
    pub fn attach_transport(&self, transport: Box<dyn DesktopTransport>) -> Result<(), String> {
        let binding =
            DesktopTransportBinding::start(self.runtime.context().network.clone(), transport)?;
        if let Some(previous) = self.transport.lock().replace(binding) {
            previous.stop();
        }
        self.host_transport.lock().take();
        Ok(())
    }

    /// Attach a queue-backed transport for a host that performs its own networking.
    pub fn attach_host_transport(&self, transport_id: impl Into<String>) -> Result<(), String> {
        let (transport, handle) = HostTransport::new(transport_id);
        let binding = DesktopTransportBinding::start(
            self.runtime.context().network.clone(),
            Box::new(transport),
        )?;
        if let Some(previous) = self.transport.lock().replace(binding) {
            previous.stop();
        }
        *self.host_transport.lock() = Some(handle);
        Ok(())
    }

    /// Wait for the next queued outbound envelope from a host-managed transport.
    pub fn wait_host_outbound(&self, timeout: Duration) -> Option<Vec<u8>> {
        self.host_transport
            .lock()
            .as_ref()
            .and_then(|transport| transport.wait_outbound(timeout))
    }

    /// Update the connection state of an attached host-managed transport.
    pub fn set_host_transport_connected(
        &self,
        connected: bool,
        detail: &str,
    ) -> Result<(), String> {
        let transport = self
            .host_transport
            .lock()
            .as_ref()
            .cloned()
            .ok_or_else(|| "host transport is not attached".to_owned())?;
        transport.set_connected(connected, detail);
        Ok(())
    }

    /// Detach and stop the active transport, if present.
    pub fn detach_transport(&self) {
        self.host_transport.lock().take();
        if let Some(transport) = self.transport.lock().take() {
            transport.stop();
        }
    }

    /// Deliver an encoded inbound envelope from a host-managed transport.
    pub fn receive_transport_envelope(&self, envelope: &[u8], source: NetworkIngressSource) {
        self.runtime
            .context()
            .network
            .receive_bytes(envelope, source);
    }

    /// Dispatch a TAK CoT XML message and return the number of accepted recipients.
    pub fn receive_tak_cot(&self, xml: &str) -> Result<usize, String> {
        self.runtime
            .dispatcher()
            .dispatch_tak_cot(xml, now_ts().seconds.max(0) as u64)
    }

    /// Report retained-history replay progress to the runtime.
    pub fn report_replay_status(&self, active: bool, scanned: u64, total: u64) {
        self.runtime
            .context()
            .network
            .report_replay_status(active, scanned, total);
    }

    /// Report replay progress together with the server's total record count.
    pub fn report_replay_status_with_server_total(
        &self,
        active: bool,
        scanned: u64,
        total: u64,
        server_total: u64,
    ) {
        self.runtime
            .context()
            .network
            .report_replay_status_with_server_total(active, scanned, total, server_total);
    }

    /// Return CPU, memory, battery, and activity state as a JSON object.
    pub fn power_snapshot(&self) -> serde_json::Value {
        let system = POWER_SYSTEM.get_or_init(|| Mutex::new(System::new().ok()));
        let mut system = system.lock();
        let pid = Pid::from_u32(std::process::id());
        let (cpu, memory) = if let Some(system) = system.as_mut() {
            system.refresh_cpu_usage();
            system.refresh_memory();
            system.refresh_processes(ProcessesToUpdate::Some(&[pid]), false);
            (
                system
                    .process(pid)
                    .map(|process| process.cpu_usage().clamp(0.0, 100.0)),
                system.process(pid).map(|process| process.memory()),
            )
        } else {
            (None, None)
        };
        serde_json::json!({
            "cpuPercent": cpu,
            "memoryBytes": memory,
            "batteryPercent": battery_percent(),
            "activity": activity_state().label(),
        })
    }
}

#[repr(C)]
/// Byte buffer allocated by the SDK and released with [`felrax_buffer_free`].
pub struct FelraxBuffer {
    /// Pointer to the first byte, or null when the buffer is empty.
    pub data: *mut u8,
    /// Number of bytes available at `data`.
    pub len: usize,
}

impl FelraxBuffer {
    fn empty() -> Self {
        Self {
            data: ptr::null_mut(),
            len: 0,
        }
    }

    fn from_vec(value: Vec<u8>) -> Self {
        let mut boxed = value.into_boxed_slice();
        let buffer = Self {
            data: boxed.as_mut_ptr(),
            len: boxed.len(),
        };
        std::mem::forget(boxed);
        buffer
    }
}

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
}

pub(crate) fn set_last_error(error: impl ToString) {
    let message = CString::new(error.to_string()).unwrap_or_else(|_| CString::default());
    LAST_ERROR.with(|slot| *slot.borrow_mut() = message);
}

unsafe fn required_string(value: *const c_char, name: &str) -> Result<String, String> {
    if value.is_null() {
        return Err(format!("{name} is required"));
    }
    unsafe { CStr::from_ptr(value) }
        .to_str()
        .map(str::to_owned)
        .map_err(|error| format!("{name} is not UTF-8: {error}"))
}

#[unsafe(no_mangle)]
/// Start the runtime with the static group key protocol.
///
/// # Safety
/// Both string pointers must reference valid NUL-terminated UTF-8 strings. The
/// returned runtime pointer must be stopped exactly once with
/// [`felrax_runtime_stop`].
pub unsafe extern "C" fn felrax_runtime_start(
    data_dir: *const c_char,
    ipc_namespace: *const c_char,
    gps: bool,
) -> *mut DesktopRuntime {
    let result = (|| {
        let data_dir = unsafe { required_string(data_dir, "data_dir") }?;
        let ipc_namespace = unsafe { required_string(ipc_namespace, "ipc_namespace") }?;
        DesktopRuntime::start(DesktopRuntimeConfig {
            data_dir: PathBuf::from(data_dir),
            ipc_namespace,
            gps,
            transport: None,
            default_protocol: GroupProtocol::StaticGroupKey,
        })
    })();
    match result {
        Ok(runtime) => Box::into_raw(Box::new(runtime)),
        Err(error) => {
            set_last_error(error);
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
/// Start the runtime with an explicitly selected group protocol.
///
/// # Safety
/// Both string pointers must reference valid NUL-terminated UTF-8 strings. The
/// returned runtime pointer must be stopped exactly once with
/// [`felrax_runtime_stop`].
pub unsafe extern "C" fn felrax_runtime_start_with_protocol(
    data_dir: *const c_char,
    ipc_namespace: *const c_char,
    gps: bool,
    protocol: u32,
) -> *mut DesktopRuntime {
    let result = (|| {
        let data_dir = unsafe { required_string(data_dir, "data_dir") }?;
        let ipc_namespace = unsafe { required_string(ipc_namespace, "ipc_namespace") }?;
        let default_protocol = protocol_from_code(protocol)?;
        DesktopRuntime::start(DesktopRuntimeConfig {
            data_dir: PathBuf::from(data_dir),
            ipc_namespace,
            gps,
            transport: None,
            default_protocol,
        })
    })();
    match result {
        Ok(runtime) => Box::into_raw(Box::new(runtime)),
        Err(error) => {
            set_last_error(error);
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
/// Register a trusted web UI and its JSON-encoded capability list.
///
/// # Safety
/// `runtime` must be live. Both string pointers must reference valid
/// NUL-terminated UTF-8 strings.
pub unsafe extern "C" fn felrax_runtime_register_web_ui(
    runtime: *mut DesktopRuntime,
    web_ui_id: *const c_char,
    capabilities_json: *const c_char,
) -> bool {
    let result = (|| {
        let runtime = unsafe { runtime.as_ref() }.ok_or("runtime is required")?;
        let web_ui_id = unsafe { required_string(web_ui_id, "web_ui_id") }?;
        let capabilities_json = unsafe { required_string(capabilities_json, "capabilities_json") }?;
        let capabilities = serde_json::from_str::<Vec<String>>(&capabilities_json)
            .map_err(|error| error.to_string())?;
        runtime.register_web_ui(web_ui_id, capabilities);
        Ok::<_, String>(())
    })();
    match result {
        Ok(()) => true,
        Err(error) => {
            set_last_error(error);
            false
        }
    }
}

#[unsafe(no_mangle)]
/// Register a trusted native plugin and its JSON-encoded capability list.
///
/// # Safety
/// `runtime` must be live. Both string pointers must reference valid
/// NUL-terminated UTF-8 strings.
pub unsafe extern "C" fn felrax_runtime_register_plugin(
    runtime: *mut DesktopRuntime,
    plugin_id: *const c_char,
    capabilities_json: *const c_char,
) -> bool {
    let result = (|| {
        let runtime = unsafe { runtime.as_ref() }.ok_or("runtime is required")?;
        let plugin_id = unsafe { required_string(plugin_id, "plugin_id") }?;
        let capabilities_json = unsafe { required_string(capabilities_json, "capabilities_json") }?;
        let capabilities = serde_json::from_str::<Vec<String>>(&capabilities_json)
            .map_err(|error| error.to_string())?;
        runtime.register_plugin(plugin_id, capabilities);
        Ok::<_, String>(())
    })();
    match result {
        Ok(()) => true,
        Err(error) => {
            set_last_error(error);
            false
        }
    }
}

#[unsafe(no_mangle)]
/// Attach the named host-managed transport to the runtime.
///
/// # Safety
/// `runtime` must be live and `transport_id` must point to a valid
/// NUL-terminated UTF-8 string.
pub unsafe extern "C" fn felrax_runtime_attach_host_transport(
    runtime: *mut DesktopRuntime,
    transport_id: *const c_char,
) -> bool {
    let result = (|| {
        let runtime = unsafe { runtime.as_ref() }.ok_or("runtime is required")?;
        let transport_id = unsafe { required_string(transport_id, "transport_id") }?;
        runtime.attach_host_transport(transport_id)
    })();
    match result {
        Ok(()) => true,
        Err(error) => {
            set_last_error(error);
            false
        }
    }
}

#[unsafe(no_mangle)]
/// Return JSON subscription credentials for a host-managed server transport.
///
/// # Safety
/// `runtime` must be a live pointer returned by a runtime start function. Free
/// the returned bytes with [`felrax_buffer_free`].
pub unsafe extern "C" fn felrax_runtime_server_credentials(
    runtime: *mut DesktopRuntime,
) -> FelraxBuffer {
    let Some(runtime) = (unsafe { runtime.as_ref() }) else {
        set_last_error("runtime is required");
        return FelraxBuffer::empty();
    };
    match runtime.server_credentials_json() {
        Ok(credentials) => FelraxBuffer::from_vec(credentials),
        Err(error) => {
            set_last_error(error);
            FelraxBuffer::empty()
        }
    }
}

#[unsafe(no_mangle)]
/// Deliver one encoded envelope from a host-managed transport.
///
/// # Safety
/// `runtime` must be live and `envelope` must be readable for `envelope_len`
/// bytes.
pub unsafe extern "C" fn felrax_runtime_deliver_inbound(
    runtime: *mut DesktopRuntime,
    envelope: *const u8,
    envelope_len: usize,
    source: u32,
) -> bool {
    let result = (|| {
        let runtime = unsafe { runtime.as_ref() }.ok_or("runtime is required")?;
        if envelope.is_null() {
            return Err("envelope is required".to_owned());
        }
        let source = match source {
            0 => NetworkIngressSource::Stream,
            1 => NetworkIngressSource::History,
            2 => NetworkIngressSource::Cache,
            3 => NetworkIngressSource::Control,
            4 => NetworkIngressSource::RouteHistory,
            5 => NetworkIngressSource::Snapshot,
            6 => NetworkIngressSource::Archive,
            _ => return Err("invalid transport source".to_owned()),
        };
        runtime.receive_transport_envelope(
            unsafe { std::slice::from_raw_parts(envelope, envelope_len) },
            source,
        );
        Ok::<_, String>(())
    })();
    match result {
        Ok(()) => true,
        Err(error) => {
            set_last_error(error);
            false
        }
    }
}

#[unsafe(no_mangle)]
/// Deliver a UTF-8 TAK CoT message and return the number of recipients reached.
///
/// # Safety
/// `runtime` must be live and `cot` must be readable for `cot_len` bytes.
pub unsafe extern "C" fn felrax_runtime_deliver_tak_cot(
    runtime: *mut DesktopRuntime,
    cot: *const u8,
    cot_len: usize,
) -> i32 {
    let result = (|| {
        let runtime = unsafe { runtime.as_ref() }.ok_or("runtime is required")?;
        if cot.is_null() {
            return Err("cot is required".to_owned());
        }
        let cot = std::str::from_utf8(unsafe { std::slice::from_raw_parts(cot, cot_len) })
            .map_err(|error| format!("cot is not UTF-8: {error}"))?;
        runtime.receive_tak_cot(cot)
    })();
    match result {
        Ok(count) => count as i32,
        Err(error) => {
            set_last_error(error);
            -1
        }
    }
}

#[unsafe(no_mangle)]
/// Update the runtime's retained-history replay progress.
///
/// # Safety
/// `runtime` must be a live pointer returned by a runtime start function.
pub unsafe extern "C" fn felrax_runtime_report_replay_status(
    runtime: *mut DesktopRuntime,
    active: bool,
    scanned: u64,
    total: u64,
) -> bool {
    let result = (|| {
        let runtime = unsafe { runtime.as_ref() }.ok_or("runtime is required")?;
        runtime.report_replay_status(active, scanned, total);
        Ok::<_, String>(())
    })();
    match result {
        Ok(()) => true,
        Err(error) => {
            set_last_error(error);
            false
        }
    }
}

#[unsafe(no_mangle)]
/// Detach the host-managed transport from a live runtime.
///
/// # Safety
/// `runtime` must be a live pointer returned by a runtime start function.
pub unsafe extern "C" fn felrax_runtime_detach_host_transport(runtime: *mut DesktopRuntime) {
    if let Some(runtime) = unsafe { runtime.as_ref() } {
        runtime.detach_transport();
    }
}

#[unsafe(no_mangle)]
/// Wait for one outbound envelope and return its SDK-allocated bytes.
///
/// # Safety
/// `runtime` must be live. `out_ptr` and `out_len` must point to writable
/// output locations; release returned bytes with [`felrax_buffer_free`].
pub unsafe extern "C" fn felrax_runtime_wait_outbound(
    runtime: *mut DesktopRuntime,
    timeout_ms: u64,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    if out_ptr.is_null() || out_len.is_null() {
        set_last_error("out_ptr and out_len are required");
        return FELRAX_ERR;
    }
    unsafe {
        *out_ptr = ptr::null_mut();
        *out_len = 0;
    }
    let Some(runtime) = (unsafe { runtime.as_ref() }) else {
        set_last_error("runtime is required");
        return FELRAX_ERR;
    };
    let Some(bytes) = runtime.wait_host_outbound(Duration::from_millis(timeout_ms.min(30_000)))
    else {
        return FELRAX_NO_MSG;
    };
    let buffer = FelraxBuffer::from_vec(bytes);
    unsafe {
        *out_ptr = buffer.data;
        *out_len = buffer.len;
    }
    FELRAX_OK
}

#[unsafe(no_mangle)]
/// Wait for a runtime notification and return its JSON encoding.
///
/// # Safety
/// `runtime` must be a live pointer returned by a runtime start function. Free
/// a nonempty result with [`felrax_buffer_free`].
pub unsafe extern "C" fn felrax_runtime_wait_notification(
    runtime: *mut DesktopRuntime,
    timeout_ms: u64,
) -> FelraxBuffer {
    let Some(runtime) = (unsafe { runtime.as_ref() }) else {
        set_last_error("runtime is required");
        return FelraxBuffer::empty();
    };
    runtime
        .wait_notification(Duration::from_millis(timeout_ms.min(30_000)))
        .and_then(|event| serde_json::to_vec(&event).ok())
        .map(FelraxBuffer::from_vec)
        .unwrap_or_else(FelraxBuffer::empty)
}

#[unsafe(no_mangle)]
/// Update whether the host-managed transport is connected and attach a status detail.
///
/// # Safety
/// `runtime` must be live and `detail` must point to a valid NUL-terminated
/// UTF-8 string.
pub unsafe extern "C" fn felrax_runtime_set_transport_connected(
    runtime: *mut DesktopRuntime,
    connected: bool,
    detail: *const c_char,
) -> bool {
    let result = (|| {
        let runtime = unsafe { runtime.as_ref() }.ok_or("runtime is required")?;
        let detail = unsafe { required_string(detail, "detail") }?;
        runtime.set_host_transport_connected(connected, &detail)
    })();
    match result {
        Ok(()) => true,
        Err(error) => {
            set_last_error(error);
            false
        }
    }
}

#[unsafe(no_mangle)]
/// Return the version of the desktop runtime C ABI.
pub extern "C" fn felrax_sdk_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
/// Send a JSON command to the runtime and return its SDK-allocated response.
///
/// # Safety
/// `runtime` must be live and `request` must be readable for `request_len`
/// bytes. Free the returned buffer with [`felrax_buffer_free`].
pub unsafe extern "C" fn felrax_runtime_request(
    runtime: *mut DesktopRuntime,
    request: *const u8,
    request_len: usize,
) -> FelraxBuffer {
    let Some(runtime) = (unsafe { runtime.as_ref() }) else {
        set_last_error("runtime is required");
        return FelraxBuffer::empty();
    };
    if request.is_null() {
        set_last_error("request is required");
        return FelraxBuffer::empty();
    }
    let request = unsafe { std::slice::from_raw_parts(request, request_len) };
    FelraxBuffer::from_vec(runtime.request(request))
}

#[unsafe(no_mangle)]
/// Wait for a plugin event and return its SDK-allocated JSON bytes.
///
/// # Safety
/// `runtime` must be live. Free a nonempty result with [`felrax_buffer_free`].
pub unsafe extern "C" fn felrax_runtime_wait_event(
    runtime: *mut DesktopRuntime,
    session_id: u64,
    timeout_ms: u64,
) -> FelraxBuffer {
    let Some(runtime) = (unsafe { runtime.as_ref() }) else {
        set_last_error("runtime is required");
        return FelraxBuffer::empty();
    };
    runtime
        .wait_event(session_id, Duration::from_millis(timeout_ms.min(30_000)))
        .map(FelraxBuffer::from_vec)
        .unwrap_or_else(FelraxBuffer::empty)
}

#[unsafe(no_mangle)]
/// Return the current power and process resource snapshot as JSON bytes.
///
/// # Safety
/// `runtime` must be live. Free a nonempty result with [`felrax_buffer_free`].
pub unsafe extern "C" fn felrax_runtime_power_snapshot(
    runtime: *mut DesktopRuntime,
) -> FelraxBuffer {
    let Some(runtime) = (unsafe { runtime.as_ref() }) else {
        set_last_error("runtime is required");
        return FelraxBuffer::empty();
    };
    FelraxBuffer::from_vec(runtime.power_snapshot().to_string().into_bytes())
}

#[unsafe(no_mangle)]
/// Release a byte buffer allocated by this SDK.
///
/// # Safety
/// `buffer` must be the exact value returned by a Felrax function that returns
/// [`FelraxBuffer`], and it must not have been freed already.
pub unsafe extern "C" fn felrax_buffer_free(buffer: FelraxBuffer) {
    if buffer.data.is_null() {
        return;
    }
    let slice = ptr::slice_from_raw_parts_mut(buffer.data, buffer.len);
    drop(unsafe { Box::from_raw(slice) });
}

#[unsafe(no_mangle)]
/// Return the last runtime error as a thread-local NUL-terminated string.
///
/// The pointer remains valid until the next SDK call that updates the error on
/// the same thread.
pub extern "C" fn felrax_runtime_last_error() -> *const c_char {
    LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

#[unsafe(no_mangle)]
/// Stop and release a runtime created by a runtime start function.
///
/// # Safety
/// A non-null pointer must be live and must not have been stopped already.
pub unsafe extern "C" fn felrax_runtime_stop(runtime: *mut DesktopRuntime) {
    if runtime.is_null() {
        return;
    }
    let runtime = unsafe { Box::from_raw(runtime) };
    runtime.stop();
}
