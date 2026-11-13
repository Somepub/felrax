//! C ABI client for communicating with registered Felrax plugins.

use felrax_core::felrax_message::Envelope;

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
    ptr,
    time::Duration,
};

/// Version of the plugin client C ABI.
pub const ABI_VERSION: u32 = 1;
/// Request completed successfully.
pub const FELRAX_OK: i32 = 0;
/// No plugin event was available before the poll or wait timed out.
pub const FELRAX_NO_MSG: i32 = 1;
/// The request failed in the host runtime.
pub const FELRAX_ERR: i32 = -1;
/// One or more supplied pointers or arguments were invalid.
pub const FELRAX_ERR_INVALID_ARGUMENT: i32 = -2;
/// A panic occurred while handling the request.
pub const FELRAX_ERR_PANIC: i32 = -3;
/// The request or response could not be decoded.
pub const FELRAX_ERR_DECODE: i32 = -4;

static INIT_LOGGER: std::sync::Once = std::sync::Once::new();

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
}

#[repr(C)]
/// Client for the local Felrax plugin IPC endpoint.
pub struct Client {
    inner: ClientInner,
}

impl Client {
    /// Connect to the local Felrax plugin endpoint.
    pub fn connect() -> Result<Self, String> {
        init_logger();
        ClientInner::connect()
            .map(|inner| Self { inner })
            .map_err(|error| error.to_string())
    }

    /// Send one serialized plugin request and return its serialized response.
    pub fn request(&mut self, request: &[u8]) -> Result<Vec<u8>, String> {
        self.inner
            .send_plugin_request(request)
            .map_err(|error| error.to_string())
    }

    /// Poll once for a serialized plugin event.
    pub fn poll_event(&mut self) -> Result<Option<Vec<u8>>, String> {
        self.inner
            .poll_plugin_event()
            .map_err(|error| error.to_string())
    }

    /// Wait for a serialized plugin event for at most `timeout`.
    pub fn wait_event(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, String> {
        self.inner
            .wait_plugin_event(timeout)
            .map_err(|error| error.to_string())
    }
}

pub fn envelope_group_id(envelope: &[u8]) -> Result<Vec<u8>, String> {
    Envelope::decode(envelope)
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

/// Client for a negotiated plugin session with the local Felrax host.
pub struct PluginSessionClient {
    inner: ClientInner,
    session_id: u64,
    request_counter: u64,
}

impl PluginSessionClient {
    /// Connect and negotiate the plugin identity, requested capabilities, and optional token.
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

    /// Return the session identifier assigned by the host.
    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    /// Send a command in the negotiated plugin session.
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

    /// Poll once for an event associated with this plugin session.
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

    /// Send a heartbeat and return the host's timestamp.
    pub fn heartbeat(&mut self) -> Result<u64, String> {
        match self.request(PluginCommand::Heartbeat)? {
            PluginResult::Heartbeat { server_time } => Ok(server_time),
            _ => Err("host returned an unexpected heartbeat result".to_owned()),
        }
    }

    /// Publish a map object and return the host's operation identifier.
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
