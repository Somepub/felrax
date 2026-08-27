use crate::{
    CallbackDesktopTransport, DesktopTransport, DesktopTransportSendCallback,
    DesktopTransportStopCallback, RestTransport, transport::DesktopTransportBinding,
};
use felrax_core::{
    platform::{PlatformConfig, init_platform, plugins::PluginManager},
    plugin::{PluginHost, capability},
    runtime::{RuntimeHandle, RuntimeHost, RuntimeOptions},
};
use galileo::MapBuilder;
use parking_lot::Mutex;
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_char, c_void},
    path::PathBuf,
    ptr,
    sync::Arc,
    time::Duration,
};

pub struct DesktopRuntimeConfig {
    pub data_dir: PathBuf,
    pub ipc_namespace: String,
    pub gps: bool,
    pub transport: Option<Box<dyn DesktopTransport>>,
}

pub struct DesktopRuntime {
    runtime: RuntimeHandle,
    plugins: Arc<PluginHost>,
    transport: Mutex<Option<DesktopTransportBinding>>,
}

impl DesktopRuntime {
    pub fn start(config: DesktopRuntimeConfig) -> Result<Self, String> {
        std::fs::create_dir_all(&config.data_dir).map_err(|error| error.to_string())?;
        PluginManager::init()?;
        let platform = init_platform(
            config.data_dir,
            PlatformConfig {
                gps: config.gps,
                ipc: true,
                discovery: true,
                ipc_namespace: config.ipc_namespace,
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
        let transport = config
            .transport
            .map(|transport| {
                DesktopTransportBinding::start(runtime.context().network.clone(), transport)
            })
            .transpose()?;
        Ok(Self {
            runtime,
            plugins,
            transport: Mutex::new(transport),
        })
    }

    pub fn register_javascript_plugin(
        &self,
        plugin_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = String>,
    ) {
        self.plugins
            .register_trusted_web_plugin(plugin_id, capabilities);
    }

    pub fn request(&self, request: &[u8]) -> Vec<u8> {
        self.plugins.handle_json(request)
    }

    pub fn wait_event(&self, session_id: u64, timeout: Duration) -> Option<Vec<u8>> {
        self.plugins.wait_json(session_id, timeout)
    }

    pub fn stop(&self) {
        if let Some(transport) = self.transport.lock().take() {
            transport.stop();
        }
        self.runtime.stop();
    }

    pub fn plugins(&self) -> &Arc<PluginHost> {
        &self.plugins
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
        Ok(())
    }

    pub fn detach_transport(&self) {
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

fn set_last_error(error: impl ToString) {
    let message = CString::new(error.to_string())
        .unwrap_or_else(|_| CString::new("Felrax runtime error").expect("static string"));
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
            transport: std::env::var("FELRAX_SERVER_URL")
                .ok()
                .map(RestTransport::new)
                .transpose()?
                .map(|transport| Box::new(transport) as Box<dyn DesktopTransport>),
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
pub unsafe extern "C" fn felrax_runtime_register_javascript_plugin(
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
        runtime.register_javascript_plugin(plugin_id, capabilities);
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
pub unsafe extern "C" fn felrax_runtime_attach_transport(
    runtime: *mut DesktopRuntime,
    transport_id: *const c_char,
    context: *mut c_void,
    send: Option<DesktopTransportSendCallback>,
    stop: Option<DesktopTransportStopCallback>,
) -> bool {
    let result = (|| {
        let runtime = unsafe { runtime.as_ref() }.ok_or("runtime is required")?;
        let transport_id = unsafe { required_string(transport_id, "transport_id") }?;
        let send = send.ok_or("transport send callback is required")?;
        runtime.attach_transport(Box::new(CallbackDesktopTransport::new(
            transport_id,
            context,
            send,
            stop,
        )))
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
pub unsafe extern "C" fn felrax_runtime_transport_receive(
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
            0 => felrax_core::network::monitor::NetworkIngressSource::Stream,
            1 => felrax_core::network::monitor::NetworkIngressSource::History,
            2 => felrax_core::network::monitor::NetworkIngressSource::Cache,
            3 => felrax_core::network::monitor::NetworkIngressSource::Control,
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
pub unsafe extern "C" fn felrax_runtime_detach_transport(runtime: *mut DesktopRuntime) {
    if let Some(runtime) = unsafe { runtime.as_ref() } {
        runtime.detach_transport();
    }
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
