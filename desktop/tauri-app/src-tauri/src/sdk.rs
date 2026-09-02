use serde_json::Value;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::Path,
    ptr,
    time::Duration,
};

#[repr(C)]
struct FelraxBuffer {
    data: *mut u8,
    len: usize,
}

type FelraxRuntime = c_void;

unsafe extern "C" {
    fn felrax_runtime_start_with_protocol(
        data_dir: *const c_char,
        ipc_namespace: *const c_char,
        gps: bool,
        protocol: u32,
    ) -> *mut FelraxRuntime;
    fn felrax_runtime_register_web_ui(
        runtime: *mut FelraxRuntime,
        web_ui_id: *const c_char,
        capabilities_json: *const c_char,
    ) -> bool;
    fn felrax_runtime_attach_rest_transport(
        runtime: *mut FelraxRuntime,
        endpoint: *const c_char,
    ) -> bool;
    fn felrax_runtime_request(
        runtime: *mut FelraxRuntime,
        request: *const u8,
        request_len: usize,
    ) -> FelraxBuffer;
    fn felrax_runtime_wait_event(
        runtime: *mut FelraxRuntime,
        session_id: u64,
        timeout_ms: u64,
    ) -> FelraxBuffer;
    fn felrax_runtime_power_snapshot(runtime: *mut FelraxRuntime) -> FelraxBuffer;
    fn felrax_runtime_stop(runtime: *mut FelraxRuntime);
    fn felrax_buffer_free(buffer: FelraxBuffer);
    fn felrax_runtime_last_error() -> *const c_char;
}

pub struct FelraxSdk {
    runtime: *mut FelraxRuntime,
}

unsafe impl Send for FelraxSdk {}
unsafe impl Sync for FelraxSdk {}

impl FelraxSdk {
    pub fn open(data_dir: &Path) -> Result<Self, String> {
        Self::open_with_protocol(data_dir, 1)
    }

    pub fn open_with_protocol(data_dir: &Path, protocol: u32) -> Result<Self, String> {
        let data_dir = CString::new(data_dir.to_string_lossy().as_bytes())
            .map_err(|_| "Felrax data path contains a NUL byte".to_owned())?;
        let namespace = CString::new("tauri")
            .map_err(|_| "invalid Tauri namespace".to_owned())?;
        let runtime = unsafe {
            felrax_runtime_start_with_protocol(
                data_dir.as_ptr(),
                namespace.as_ptr(),
                true,
                protocol,
            )
        };
        if runtime.is_null() {
            return Err(last_error());
        }
        Ok(Self { runtime })
    }

    pub fn register_web_ui(&self, id: &str, capabilities: &[String]) -> Result<(), String> {
        let id = CString::new(id).map_err(|_| "web UI id contains a NUL byte".to_owned())?;
        let capabilities =
            CString::new(serde_json::to_string(capabilities).map_err(|error| error.to_string())?)
                .map_err(|_| "capabilities contain a NUL byte".to_owned())?;
        let ok = unsafe {
            felrax_runtime_register_web_ui(self.runtime, id.as_ptr(), capabilities.as_ptr())
        };
        if ok { Ok(()) } else { Err(last_error()) }
    }

    pub fn attach_rest_transport(&self, endpoint: &str) -> Result<(), String> {
        let endpoint =
            CString::new(endpoint).map_err(|_| "REST endpoint contains a NUL byte".to_owned())?;
        let ok = unsafe { felrax_runtime_attach_rest_transport(self.runtime, endpoint.as_ptr()) };
        if ok { Ok(()) } else { Err(last_error()) }
    }

    pub fn request(&self, request: &[u8]) -> Result<Vec<u8>, String> {
        let buffer =
            unsafe { felrax_runtime_request(self.runtime, request.as_ptr(), request.len()) };
        self.take_buffer(buffer)
    }

    pub fn wait_event(
        &self,
        session_id: u64,
        timeout: Duration,
    ) -> Result<Option<Vec<u8>>, String> {
        let buffer = unsafe {
            felrax_runtime_wait_event(
                self.runtime,
                session_id,
                timeout.as_millis().min(30_000) as u64,
            )
        };
        if buffer.data.is_null() || buffer.len == 0 {
            return Ok(None);
        }
        self.take_buffer(buffer).map(Some)
    }

    pub fn power_snapshot(&self) -> Result<Value, String> {
        let buffer = unsafe { felrax_runtime_power_snapshot(self.runtime) };
        let bytes = self.take_buffer(buffer)?;
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())
    }

    fn take_buffer(&self, buffer: FelraxBuffer) -> Result<Vec<u8>, String> {
        if buffer.data.is_null() {
            return Err(last_error());
        }
        let bytes = unsafe { std::slice::from_raw_parts(buffer.data, buffer.len).to_vec() };
        unsafe { felrax_buffer_free(buffer) };
        Ok(bytes)
    }
}

impl Drop for FelraxSdk {
    fn drop(&mut self) {
        if !self.runtime.is_null() {
            unsafe { felrax_runtime_stop(self.runtime) };
            self.runtime = ptr::null_mut();
        }
    }
}

fn last_error() -> String {
    let pointer = unsafe { felrax_runtime_last_error() };
    if pointer.is_null() {
        return "Felrax SDK runtime error".to_owned();
    }
    unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .unwrap_or("Felrax SDK runtime error")
        .to_owned()
}
