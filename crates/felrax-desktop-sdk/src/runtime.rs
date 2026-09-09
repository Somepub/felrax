use crate::rest_transport::RestTransport;
use crate::{
    DesktopTransport, HostTransport, HostTransportHandle, transport::DesktopTransportBinding,
};
use felrax_core::network::monitor::NetworkIngressSource;
use felrax_core::{
    group::{GroupProtocol, GroupProtocolConfig},
    platform::{PlatformConfig, init_platform, plugins::PluginManager},
    plugin::PluginHost,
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

static POWER_SYSTEM: std::sync::OnceLock<Mutex<System>> = std::sync::OnceLock::new();

fn protocol_from_code(code: u32) -> Result<GroupProtocol, String> {
    match code {
        0 => Ok(GroupProtocol::Mls),
        1 => Ok(GroupProtocol::StaticGroupKey),
        2 => Ok(GroupProtocol::TransportOnly),
        _ => Err(format!("unsupported group protocol code {code}")),
    }
}

fn protocol_storage_namespace(protocol: GroupProtocol) -> &'static str {
    match protocol {
        GroupProtocol::Mls => "mls",
        GroupProtocol::StaticGroupKey => "static-group-key",
        GroupProtocol::TransportOnly => "transport-only",
    }
}

pub struct DesktopRuntimeConfig {
    pub data_dir: PathBuf,
    pub ipc_namespace: String,
    pub gps: bool,
    pub transport: Option<Box<dyn DesktopTransport>>,
    pub default_protocol: Option<GroupProtocol>,
    pub group_protocols: GroupProtocolConfig,
}

pub struct DesktopRuntime {
    runtime: RuntimeHandle,
    plugins: Arc<PluginHost>,
    data_dir: PathBuf,
    default_protocol: Option<GroupProtocol>,
    transport: Mutex<Option<DesktopTransportBinding>>,
    host_transport: Mutex<Option<HostTransportHandle>>,
}

impl DesktopRuntime {
    pub fn runtime_handle(&self) -> RuntimeHandle {
        self.runtime.clone()
    }

    pub(crate) fn data_dir(&self) -> &PathBuf {
        &self.data_dir
    }

    pub fn start(config: DesktopRuntimeConfig) -> Result<Self, String> {
        if config.group_protocols.first_enabled().is_none() {
            return Err("at least one Felrax group protocol must be enabled".to_owned());
        }
        if config
            .default_protocol
            .is_some_and(|protocol| !config.group_protocols.allows(protocol))
        {
            return Err("selected Felrax group protocol is disabled".to_owned());
        }
        let data_dir = match config.default_protocol {
            Some(protocol) if protocol != GroupProtocol::Mls => config
                .data_dir
                .join("protocols")
                .join(protocol_storage_namespace(protocol)),
            _ => config.data_dir.clone(),
        };
        std::fs::create_dir_all(&data_dir).map_err(|error| error.to_string())?;
        PluginManager::init()?;
        let platform = init_platform(
            data_dir.clone(),
            PlatformConfig {
                gps: config.gps,
                defer_gps_start: false,
                ipc: true,
                discovery: true,
                ipc_namespace: config.ipc_namespace,
                default_protocol: config.default_protocol,
                group_protocols: config.group_protocols,
            },
        )?;
        let plugins = platform.context.plugins.clone();
        let tile_cache = data_dir.join("tile_cache");
        let tile_layer = RasterTileLayerBuilder::new_osm()
            .with_file_cache_modifier_checked(tile_cache, Box::new(remove_parameters_modifier))
            .build()
            .map_err(|error| format!("failed to create map tile layer: {error}"))?;
        let map = MapBuilder::default()
            .with_latlon(59.437, 24.7536)
            .with_z_level(8)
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
        })
    }

    pub fn register_web_ui(
        &self,
        web_ui_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = String>,
    ) {
        self.plugins
            .register_trusted_web_plugin(web_ui_id, capabilities);
    }

    pub fn register_plugin(
        &self,
        plugin_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = String>,
    ) {
        self.plugins
            .register_trusted_plugin(plugin_id, capabilities);
    }

    pub fn request(&self, request: &[u8]) -> Vec<u8> {
        self.plugins.handle_json(request)
    }

    pub fn wait_event(&self, session_id: u64, timeout: Duration) -> Option<Vec<u8>> {
        self.plugins.wait_json(session_id, timeout)
    }

    pub fn stop(&self) {
        self.host_transport.lock().take();
        if let Some(transport) = self.transport.lock().take() {
            transport.stop();
        }
        self.runtime.stop();
    }

    pub fn plugins(&self) -> &Arc<PluginHost> {
        &self.plugins
    }

    pub fn default_protocol(&self) -> Option<GroupProtocol> {
        self.default_protocol
    }

    pub fn transport_status(&self) -> Option<crate::DesktopTransportStatus> {
        self.transport
            .lock()
            .as_ref()
            .map(DesktopTransportBinding::status)
    }

    pub fn attach_transport(&self, transport: Box<dyn DesktopTransport>) -> Result<(), String> {
        let binding =
            DesktopTransportBinding::start(self.runtime.context().network.clone(), transport)?;
        if let Some(previous) = self.transport.lock().replace(binding) {
            previous.stop();
        }
        self.host_transport.lock().take();
        Ok(())
    }

    pub fn attach_rest_transport(&self, endpoint: impl Into<String>) -> Result<(), String> {
        self.attach_transport(Box::new(RestTransport::with_replay_cache(
            endpoint,
            self.data_dir.join("rest-replay.pb"),
        )?))
    }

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

    pub fn wait_host_outbound(&self, timeout: Duration) -> Option<Vec<u8>> {
        self.host_transport
            .lock()
            .as_ref()
            .and_then(|transport| transport.wait_outbound(timeout))
    }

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

    pub fn detach_transport(&self) {
        self.host_transport.lock().take();
        if let Some(transport) = self.transport.lock().take() {
            transport.stop();
        }
    }

    pub fn receive_transport_envelope(
        &self,
        envelope: &[u8],
        source: felrax_core::network::monitor::NetworkIngressSource,
    ) {
        self.runtime
            .context()
            .network
            .receive_bytes(envelope, source);
    }

    pub fn receive_tak_cot(&self, xml: &str) -> Result<usize, String> {
        self.runtime
            .dispatcher()
            .dispatch_tak_cot(xml, felrax_core::time::now_ts().seconds.max(0) as u64)
    }

    pub fn report_replay_status(&self, active: bool, scanned: u64, total: u64) {
        self.runtime
            .context()
            .network
            .report_replay_status(active, scanned, total);
    }

    pub fn power_snapshot(&self) -> serde_json::Value {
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
}

#[repr(C)]
pub struct FelraxBuffer {
    pub data: *mut u8,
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
            default_protocol: Some(GroupProtocol::StaticGroupKey),
            group_protocols: GroupProtocolConfig::default(),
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
pub unsafe extern "C" fn felrax_runtime_start_with_protocol(
    data_dir: *const c_char,
    ipc_namespace: *const c_char,
    gps: bool,
    protocol: u32,
) -> *mut DesktopRuntime {
    let result = (|| {
        let data_dir = unsafe { required_string(data_dir, "data_dir") }?;
        let ipc_namespace = unsafe { required_string(ipc_namespace, "ipc_namespace") }?;
        let default_protocol = Some(protocol_from_code(protocol)?);
        DesktopRuntime::start(DesktopRuntimeConfig {
            data_dir: PathBuf::from(data_dir),
            ipc_namespace,
            gps,
            transport: None,
            default_protocol,
            group_protocols: GroupProtocolConfig::default(),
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
pub unsafe extern "C" fn felrax_runtime_start_with_protocol_config(
    data_dir: *const c_char,
    ipc_namespace: *const c_char,
    gps: bool,
    default_protocol: i32,
    protocols_mask: u32,
) -> *mut DesktopRuntime {
    let result = (|| {
        let data_dir = unsafe { required_string(data_dir, "data_dir") }?;
        let ipc_namespace = unsafe { required_string(ipc_namespace, "ipc_namespace") }?;
        let default_protocol = if default_protocol < 0 {
            None
        } else {
            Some(protocol_from_code(default_protocol as u32)?)
        };
        DesktopRuntime::start(DesktopRuntimeConfig {
            data_dir: PathBuf::from(data_dir),
            ipc_namespace,
            gps,
            transport: None,
            default_protocol,
            group_protocols: GroupProtocolConfig::from_mask(protocols_mask),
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
pub unsafe extern "C" fn felrax_runtime_detach_host_transport(runtime: *mut DesktopRuntime) {
    if let Some(runtime) = unsafe { runtime.as_ref() } {
        runtime.detach_transport();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_runtime_wait_outbound(
    runtime: *mut DesktopRuntime,
    timeout_ms: u64,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    if out_ptr.is_null() || out_len.is_null() {
        set_last_error("out_ptr and out_len are required");
        return crate::FELRAX_ERR;
    }
    unsafe {
        *out_ptr = ptr::null_mut();
        *out_len = 0;
    }
    let Some(runtime) = (unsafe { runtime.as_ref() }) else {
        set_last_error("runtime is required");
        return crate::FELRAX_ERR;
    };
    let Some(bytes) = runtime.wait_host_outbound(Duration::from_millis(timeout_ms.min(30_000)))
    else {
        return crate::FELRAX_NO_MSG;
    };
    let buffer = FelraxBuffer::from_vec(bytes);
    unsafe {
        *out_ptr = buffer.data;
        *out_len = buffer.len;
    }
    crate::FELRAX_OK
}

#[unsafe(no_mangle)]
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
pub extern "C" fn felrax_sdk_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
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
pub unsafe extern "C" fn felrax_runtime_attach_rest_transport(
    runtime: *mut DesktopRuntime,
    endpoint: *const c_char,
) -> bool {
    let result = (|| {
        let runtime = unsafe { runtime.as_ref() }.ok_or("runtime is required")?;
        let endpoint = unsafe { required_string(endpoint, "endpoint") }?;
        runtime.attach_rest_transport(endpoint)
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
pub unsafe extern "C" fn felrax_buffer_free(buffer: FelraxBuffer) {
    if buffer.data.is_null() {
        return;
    }
    let slice = ptr::slice_from_raw_parts_mut(buffer.data, buffer.len);
    drop(unsafe { Box::from_raw(slice) });
}

#[unsafe(no_mangle)]
pub extern "C" fn felrax_runtime_last_error() -> *const c_char {
    LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_runtime_stop(runtime: *mut DesktopRuntime) {
    if runtime.is_null() {
        return;
    }
    let runtime = unsafe { Box::from_raw(runtime) };
    runtime.stop();
}
