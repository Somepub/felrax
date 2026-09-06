mod rest_transport;
mod runtime;
mod transport;

pub use felrax_core::group::{GroupProtocol, GroupProtocolConfig};
use felrax_core::platform::ipc::ClientInner;
use felrax_core::plugin::{
    PLUGIN_API_VERSION, PluginCommand, PluginEventEnvelope, PluginRequestEnvelope,
    PluginResponseEnvelope, PluginResult,
};
pub use rest_transport::RestTransport;
pub use runtime::{DesktopRuntime, DesktopRuntimeConfig};
use std::{ptr, slice};
pub use transport::{
    DesktopTransport, DesktopTransportSession, DesktopTransportStatus, HostTransport,
    HostTransportHandle,
};

pub const FELRAX_OK: i32 = 0;
pub const FELRAX_NO_MSG: i32 = 1;
pub const FELRAX_ERR: i32 = -1;
pub const FELRAX_ERR_INVALID_ARGUMENT: i32 = -2;
pub const FELRAX_ERR_PANIC: i32 = -3;
pub const FELRAX_ERR_DECODE: i32 = -4;

static INIT_LOGGER: std::sync::Once = std::sync::Once::new();

#[repr(C)]
pub struct Client {
    inner: ClientInner,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_client_connect() -> *mut Client {
    init_logger();
    log::debug!("Connecting to endpoint");
    match ClientInner::connect() {
        Ok(inner) => Box::into_raw(Box::new(Client { inner })),
        Err(e) => {
            log::error!("ClientInner::connect failed: {}", e);
            runtime::set_last_error(&e);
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
    reset_output(out_ptr, out_len);
    if client.is_null() || in_ptr.is_null() || out_ptr.is_null() || out_len.is_null() {
        runtime::set_last_error("invalid plugin request arguments");
        return FELRAX_ERR_INVALID_ARGUMENT;
    }
    unsafe {
        let request = slice::from_raw_parts(in_ptr, in_len);
        match std::panic::catch_unwind(|| (*client).inner.send_plugin_request(request)) {
            Ok(Ok(response)) => write_output(response, out_ptr, out_len),
            Ok(Err(error)) => {
                log::error!("plugin request error: {}", error);
                runtime::set_last_error(&error);
                FELRAX_ERR
            }
            Err(_) => {
                log::error!("plugin request panicked");
                runtime::set_last_error("plugin request panicked");
                FELRAX_ERR_PANIC
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_plugin_poll_event(
    client: *mut Client,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    reset_output(out_ptr, out_len);
    if client.is_null() || out_ptr.is_null() || out_len.is_null() {
        runtime::set_last_error("invalid plugin poll arguments");
        return FELRAX_ERR_INVALID_ARGUMENT;
    }
    unsafe {
        match std::panic::catch_unwind(|| (*client).inner.poll_plugin_event()) {
            Ok(Ok(Some(event))) => write_output(event, out_ptr, out_len),
            Ok(Ok(None)) => FELRAX_NO_MSG,
            Ok(Err(error)) => {
                log::error!("plugin event poll error: {}", error);
                runtime::set_last_error(&error);
                FELRAX_ERR
            }
            Err(_) => {
                log::error!("plugin event poll panicked");
                runtime::set_last_error("plugin event poll panicked");
                FELRAX_ERR_PANIC
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_plugin_wait_event(
    client: *mut Client,
    timeout_ms: u64,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    reset_output(out_ptr, out_len);
    if client.is_null() || out_ptr.is_null() || out_len.is_null() {
        runtime::set_last_error("invalid plugin wait arguments");
        return FELRAX_ERR_INVALID_ARGUMENT;
    }
    unsafe {
        match std::panic::catch_unwind(|| {
            (*client)
                .inner
                .wait_plugin_event(std::time::Duration::from_millis(timeout_ms))
        }) {
            Ok(Ok(Some(event))) => write_output(event, out_ptr, out_len),
            Ok(Ok(None)) => FELRAX_NO_MSG,
            Ok(Err(error)) => {
                log::error!("plugin event wait error: {error}");
                runtime::set_last_error(&error);
                FELRAX_ERR
            }
            Err(_) => {
                log::error!("plugin event wait panicked");
                runtime::set_last_error("plugin event wait panicked");
                FELRAX_ERR_PANIC
            }
        }
    }
}

fn reset_output(out_ptr: *mut *mut u8, out_len: *mut usize) {
    unsafe {
        if !out_ptr.is_null() {
            *out_ptr = ptr::null_mut();
        }
        if !out_len.is_null() {
            *out_len = 0;
        }
    }
}

unsafe fn write_output(bytes: Vec<u8>, out_ptr: *mut *mut u8, out_len: *mut usize) -> i32 {
    if bytes.is_empty() {
        reset_output(out_ptr, out_len);
        return FELRAX_OK;
    }
    let boxed = bytes.into_boxed_slice();
    unsafe {
        *out_len = boxed.len();
        *out_ptr = Box::into_raw(boxed) as *mut u8;
    }
    FELRAX_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_client_close(client: *mut Client) {
    if client.is_null() {
        return;
    }
    unsafe {
        drop(Box::from_raw(client));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_free(p: *mut u8, len: usize) {
    if p.is_null() {
        return;
    }

    let raw = ptr::slice_from_raw_parts_mut(p, len);
    unsafe {
        drop(Box::<[u8]>::from_raw(raw));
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
    use prost::Message as _;

    if envelope.is_null() || out_len.is_null() {
        runtime::set_last_error("invalid envelope group-id arguments");
        return FELRAX_ERR_INVALID_ARGUMENT;
    }
    unsafe { *out_len = 0 };
    let bytes = unsafe { std::slice::from_raw_parts(envelope, envelope_len) };
    let Ok(decoded) = felrax_core::felrax_message::Envelope::decode(bytes) else {
        runtime::set_last_error("unable to decode envelope");
        return FELRAX_ERR_DECODE;
    };
    let group_id = decoded.group_id;
    if group_id.len() > out_capacity {
        runtime::set_last_error("group-id output buffer is too small");
        return FELRAX_ERR_INVALID_ARGUMENT;
    }
    if !group_id.is_empty() {
        if out.is_null() {
            runtime::set_last_error("group-id output buffer is required");
            return FELRAX_ERR_INVALID_ARGUMENT;
        }
        unsafe { std::ptr::copy_nonoverlapping(group_id.as_ptr(), out, group_id.len()) };
    }
    unsafe { *out_len = group_id.len() };
    FELRAX_OK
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
        if self.session_id == 0 {
            return;
        }
        let _ = self.request(PluginCommand::Disconnect);
    }
}
