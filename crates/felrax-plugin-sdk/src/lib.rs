use felrax_core::{
    platform::ipc::ClientInner,
    plugin::{
        PLUGIN_API_VERSION, PluginCommand, PluginEventEnvelope, PluginRequestEnvelope,
        PluginResponseEnvelope, PluginResult,
    },
};
use prost::Message as _;
use std::{
    cell::RefCell,
    ffi::{CString, c_char},
    ptr, slice,
    time::Duration,
};

pub const ABI_VERSION: u32 = 1;
pub const FELRAX_OK: i32 = 0;
pub const FELRAX_NO_MSG: i32 = 1;
pub const FELRAX_ERR: i32 = -1;
pub const FELRAX_ERR_INVALID_ARGUMENT: i32 = -2;
pub const FELRAX_ERR_PANIC: i32 = -3;
pub const FELRAX_ERR_DECODE: i32 = -4;

static INIT_LOGGER: std::sync::Once = std::sync::Once::new();

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
}

#[repr(C)]
pub struct Client {
    inner: ClientInner,
}

impl Client {
    pub fn connect() -> Result<Self, String> {
        init_logger();
        ClientInner::connect()
            .map(|inner| Self { inner })
            .map_err(|error| error.to_string())
    }

    pub fn request(&mut self, request: &[u8]) -> Result<Vec<u8>, String> {
        self.inner
            .send_plugin_request(request)
            .map_err(|error| error.to_string())
    }

    pub fn poll_event(&mut self) -> Result<Option<Vec<u8>>, String> {
        self.inner
            .poll_plugin_event()
            .map_err(|error| error.to_string())
    }

    pub fn wait_event(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        self.inner
            .wait_plugin_event(timeout)
            .map_err(|error| error.to_string())
    }
}

pub fn envelope_group_id(envelope: &[u8]) -> Result<Vec<u8>, String> {
    felrax_core::felrax_message::Envelope::decode(envelope)
        .map(|decoded| decoded.group_id)
        .map_err(|error| format!("unable to decode envelope: {error}"))
}

pub fn set_last_error(error: impl ToString) {
    let message = CString::new(error.to_string()).unwrap_or_else(|_| CString::default());
    LAST_ERROR.with(|slot| *slot.borrow_mut() = message);
}

pub fn last_error() -> *const c_char {
    LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

pub unsafe fn reset_output(out_ptr: *mut *mut u8, out_len: *mut usize) {
    if !out_ptr.is_null() {
        unsafe { *out_ptr = ptr::null_mut() };
    }
    if !out_len.is_null() {
        unsafe { *out_len = 0 };
    }
}

pub unsafe fn write_output(bytes: Vec<u8>, out_ptr: *mut *mut u8, out_len: *mut usize) -> i32 {
    if bytes.is_empty() {
        unsafe { reset_output(out_ptr, out_len) };
        return FELRAX_OK;
    }
    let boxed = bytes.into_boxed_slice();
    unsafe {
        *out_len = boxed.len();
        *out_ptr = Box::into_raw(boxed) as *mut u8;
    }
    FELRAX_OK
}

pub unsafe fn free_buffer(pointer: *mut u8, length: usize) {
    if pointer.is_null() {
        return;
    }
    let raw = ptr::slice_from_raw_parts_mut(pointer, length);
    drop(unsafe { Box::<[u8]>::from_raw(raw) });
}

fn init_logger() {
    INIT_LOGGER.call_once(|| {
        let _ = env_logger::builder().is_test(false).try_init();
    });
}

pub struct PluginSessionClient {
    inner: ClientInner,
    session_id: u64,
    request_counter: u64,
}

impl PluginSessionClient {
    pub fn connect(
        plugin_id: impl Into<String>,
        capabilities: Vec<String>,
        token: Option<String>,
    ) -> Result<Self, String> {
        let plugin_id = plugin_id.into();
        let token = token.or_else(|| std::env::var("FELRAX_PLUGIN_TOKEN").ok());
        let mut client = Self {
            inner: ClientInner::connect().map_err(|error| error.to_string())?,
            session_id: 0,
            request_counter: 0,
        };
        let response = client.send_envelope(PluginRequestEnvelope {
            request_id: "connect".to_owned(),
            session_id: None,
            command: PluginCommand::Connect {
                plugin_id,
                api_version: PLUGIN_API_VERSION,
                token,
                capabilities,
            },
        })?;
        client.session_id = response
            .session_id
            .ok_or_else(|| "host did not return a plugin session".to_owned())?;
        Ok(client)
    }

    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    pub fn request(&mut self, command: PluginCommand) -> Result<PluginResult, String> {
        self.request_counter = self.request_counter.saturating_add(1);
        let response = self.send_envelope(PluginRequestEnvelope {
            request_id: format!("request-{}", self.request_counter),
            session_id: Some(self.session_id),
            command,
        })?;
        response
            .result
            .ok_or_else(|| "host returned no plugin result".to_owned())
    }

    pub fn poll_event(&mut self) -> Result<Option<PluginEventEnvelope>, String> {
        let Some(bytes) = self
            .inner
            .poll_plugin_event()
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    pub fn heartbeat(&mut self) -> Result<u64, String> {
        match self.request(PluginCommand::Heartbeat)? {
            PluginResult::Heartbeat { server_time } => Ok(server_time),
            _ => Err("host returned an unexpected heartbeat result".to_owned()),
        }
    }

    pub fn publish_map_object(
        &mut self,
        id: impl Into<String>,
        groups: Vec<String>,
    ) -> Result<String, String> {
        match self.request(PluginCommand::PublishMapObject {
            id: id.into(),
            groups,
        })? {
            PluginResult::PublishAccepted { operation_id } => Ok(operation_id),
            _ => Err("host returned an unexpected publish result".to_owned()),
        }
    }

    fn send_envelope(
        &mut self,
        request: PluginRequestEnvelope,
    ) -> Result<PluginResponseEnvelope, String> {
        let bytes = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
        let response = self
            .inner
            .send_plugin_request(&bytes)
            .map_err(|error| error.to_string())?;
        let response: PluginResponseEnvelope =
            serde_json::from_slice(&response).map_err(|error| error.to_string())?;
        if response.ok {
            Ok(response)
        } else {
            Err(response
                .error
                .map(|error| format!("{}: {}", error.code, error.message))
                .unwrap_or_else(|| "plugin request failed".to_owned()))
        }
    }
}

impl Drop for PluginSessionClient {
    fn drop(&mut self) {
        if self.session_id != 0 {
            let _ = self.request(PluginCommand::Disconnect);
        }
    }
}

#[cfg(feature = "ffi")]
mod ffi {
    use super::*;
    use std::panic::AssertUnwindSafe;

    #[unsafe(no_mangle)]
    pub extern "C" fn felrax_plugin_sdk_abi_version() -> u32 {
        ABI_VERSION
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn felrax_client_connect() -> *mut Client {
        match Client::connect() {
            Ok(client) => Box::into_raw(Box::new(client)),
            Err(error) => {
                set_last_error(error);
                ptr::null_mut()
            }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn felrax_plugin_request(
        client: *mut Client,
        in_ptr: *const u8,
        in_len: usize,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
    ) -> i32 {
        unsafe { reset_output(out_ptr, out_len) };
        if client.is_null() || in_ptr.is_null() || out_ptr.is_null() || out_len.is_null() {
            set_last_error("invalid plugin request arguments");
            return FELRAX_ERR_INVALID_ARGUMENT;
        }
        let request = unsafe { slice::from_raw_parts(in_ptr, in_len) };
        match std::panic::catch_unwind(AssertUnwindSafe(|| {
            unsafe { &mut *client }.request(request)
        })) {
            Ok(Ok(response)) => unsafe { write_output(response, out_ptr, out_len) },
            Ok(Err(error)) => {
                set_last_error(error);
                FELRAX_ERR
            }
            Err(_) => {
                set_last_error("plugin request panicked");
                FELRAX_ERR_PANIC
            }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn felrax_plugin_poll_event(
        client: *mut Client,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
    ) -> i32 {
        unsafe { poll_or_wait(client, None, out_ptr, out_len) }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn felrax_plugin_wait_event(
        client: *mut Client,
        timeout_ms: u64,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
    ) -> i32 {
        unsafe {
            poll_or_wait(
                client,
                Some(Duration::from_millis(timeout_ms)),
                out_ptr,
                out_len,
            )
        }
    }

    unsafe fn poll_or_wait(
        client: *mut Client,
        timeout: Option<Duration>,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
    ) -> i32 {
        unsafe { reset_output(out_ptr, out_len) };
        if client.is_null() || out_ptr.is_null() || out_len.is_null() {
            set_last_error("invalid plugin event arguments");
            return FELRAX_ERR_INVALID_ARGUMENT;
        }
        let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let client = unsafe { &mut *client };
            match timeout {
                Some(timeout) => client.wait_event(timeout),
                None => client.poll_event(),
            }
        }));
        match result {
            Ok(Ok(Some(event))) => unsafe { write_output(event, out_ptr, out_len) },
            Ok(Ok(None)) => FELRAX_NO_MSG,
            Ok(Err(error)) => {
                set_last_error(error);
                FELRAX_ERR
            }
            Err(_) => {
                set_last_error("plugin event poll panicked");
                FELRAX_ERR_PANIC
            }
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn felrax_envelope_group_id(
        envelope: *const u8,
        envelope_len: usize,
        out: *mut u8,
        out_capacity: usize,
        out_len: *mut usize,
    ) -> i32 {
        if envelope.is_null() || out_len.is_null() {
            set_last_error("invalid envelope group-id arguments");
            return FELRAX_ERR_INVALID_ARGUMENT;
        }
        unsafe { *out_len = 0 };
        let bytes = unsafe { slice::from_raw_parts(envelope, envelope_len) };
        let group_id = match envelope_group_id(bytes) {
            Ok(group_id) => group_id,
            Err(error) => {
                set_last_error(error);
                return FELRAX_ERR_DECODE;
            }
        };
        if group_id.len() > out_capacity || (!group_id.is_empty() && out.is_null()) {
            set_last_error("group-id output buffer is too small or missing");
            return FELRAX_ERR_INVALID_ARGUMENT;
        }
        if !group_id.is_empty() {
            unsafe { ptr::copy_nonoverlapping(group_id.as_ptr(), out, group_id.len()) };
        }
        unsafe { *out_len = group_id.len() };
        FELRAX_OK
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn felrax_plugin_last_error() -> *const c_char {
        last_error()
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn felrax_client_close(client: *mut Client) {
        if !client.is_null() {
            drop(unsafe { Box::from_raw(client) });
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn felrax_free(pointer: *mut u8, length: usize) {
        unsafe { free_buffer(pointer, length) };
    }
}
