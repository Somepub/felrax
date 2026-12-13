use super::{DesktopRuntime, DesktopRuntimeConfig, GroupProtocol, protocol_from_code};
use crate::{FELRAX_ERR, FELRAX_NO_MSG, FELRAX_OK};
use felrax_core::network::monitor::NetworkIngressSource;
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_char},
    path::PathBuf,
    ptr,
    time::Duration,
};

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
pub unsafe extern "C" fn felrax_runtime_start(
    data_dir: *const c_char,
    ipc_namespace: *const c_char,
    _gps: bool,
) -> *mut DesktopRuntime {
    let result = (|| {
        let data_dir = unsafe { required_string(data_dir, "data_dir") }?;
        let _ipc_namespace = unsafe { required_string(ipc_namespace, "ipc_namespace") }?;
        DesktopRuntime::start(DesktopRuntimeConfig {
            data_dir: PathBuf::from(data_dir),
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
pub unsafe extern "C" fn felrax_runtime_start_with_protocol(
    data_dir: *const c_char,
    ipc_namespace: *const c_char,
    _gps: bool,
    protocol: u32,
) -> *mut DesktopRuntime {
    let result = (|| {
        let data_dir = unsafe { required_string(data_dir, "data_dir") }?;
        let _ipc_namespace = unsafe { required_string(ipc_namespace, "ipc_namespace") }?;
        let default_protocol = protocol_from_code(protocol)?;
        DesktopRuntime::start(DesktopRuntimeConfig {
            data_dir: PathBuf::from(data_dir),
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
pub unsafe extern "C" fn felrax_runtime_detach_host_transport(runtime: *mut DesktopRuntime) {
    if let Some(runtime) = unsafe { runtime.as_ref() } {
        runtime.detach_transport();
    }
}

#[unsafe(no_mangle)]
/// Wait for one outbound envelope and return its SDK-allocated bytes.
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
pub unsafe extern "C" fn felrax_buffer_free(buffer: FelraxBuffer) {
    if buffer.data.is_null() {
        return;
    }
    let slice = ptr::slice_from_raw_parts_mut(buffer.data, buffer.len);
    drop(unsafe { Box::from_raw(slice) });
}

#[unsafe(no_mangle)]
/// Return the last runtime error as a thread-local NUL-terminated string.
pub extern "C" fn felrax_runtime_last_error() -> *const c_char {
    LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

#[unsafe(no_mangle)]
/// Stop and release a runtime created by a runtime start function.
pub unsafe extern "C" fn felrax_runtime_stop(runtime: *mut DesktopRuntime) {
    if runtime.is_null() {
        return;
    }
    let runtime = unsafe { Box::from_raw(runtime) };
    runtime.stop();
}
