//! Native desktop runtime and C ABI for embedding Felrax in desktop applications.

pub use felrax_core::group::GroupProtocol;

mod native_ui;
mod plugin_sdk;
mod rest_transport;
mod runtime;
mod transport;

pub use felrax_core::notifications::{NotificationEvent, NotificationKind};
pub use native_ui::FelraxNativeUi;
pub use plugin_sdk::{
    Client, FELRAX_ERR, FELRAX_ERR_DECODE, FELRAX_ERR_INVALID_ARGUMENT, FELRAX_ERR_PANIC,
    FELRAX_NO_MSG, FELRAX_OK, PluginSessionClient,
};
pub use rest_transport::RestTransport;
pub use runtime::{DesktopRuntime, DesktopRuntimeConfig, felrax_sdk_abi_version};
use std::{ptr, slice, time::Duration};
pub use transport::{
    DesktopTransport, DesktopTransportSession, DesktopTransportStatus, HostTransport,
    HostTransportHandle,
};

#[unsafe(no_mangle)]
/// Return the version of the plugin client C ABI provided by this library.
pub extern "C" fn felrax_plugin_sdk_abi_version() -> u32 {
    plugin_sdk::ABI_VERSION
}

#[unsafe(no_mangle)]
/// Create a plugin client connected to the local Felrax runtime.
///
/// The returned pointer must be released with [`felrax_client_close`]. A null
/// pointer indicates failure; read the cause with [`felrax_plugin_last_error`].
pub extern "C" fn felrax_client_connect() -> *mut Client {
    match Client::connect() {
        Ok(client) => Box::into_raw(Box::new(client)),
        Err(error) => {
            plugin_sdk::set_last_error(error);
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
/// Send a JSON request through a plugin client and allocate its response buffer.
///
/// The caller must release a returned response with [`felrax_free`].
///
/// # Safety
/// `client` must be a live pointer returned by [`felrax_client_connect`]. The
/// input range must be readable for `in_len` bytes. `out_ptr` and `out_len`
/// must point to writable output locations.
pub unsafe extern "C" fn felrax_plugin_request(
    client: *mut Client,
    in_ptr: *const u8,
    in_len: usize,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    unsafe { plugin_sdk::reset_output(out_ptr, out_len) };
    if client.is_null() || in_ptr.is_null() || out_ptr.is_null() || out_len.is_null() {
        plugin_sdk::set_last_error("invalid plugin request arguments");
        return FELRAX_ERR_INVALID_ARGUMENT;
    }
    let request = unsafe { slice::from_raw_parts(in_ptr, in_len) };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        unsafe { &mut *client }.request(request)
    })) {
        Ok(Ok(response)) => unsafe { plugin_sdk::write_output(response, out_ptr, out_len) },
        Ok(Err(error)) => {
            plugin_sdk::set_last_error(error);
            FELRAX_ERR
        }
        Err(_) => {
            plugin_sdk::set_last_error("plugin request panicked");
            FELRAX_ERR_PANIC
        }
    }
}

#[unsafe(no_mangle)]
/// Poll a plugin client for an event without waiting.
///
/// Returns [`FELRAX_NO_MSG`] when no event is ready. Event bytes must be released
/// with [`felrax_free`].
///
/// # Safety
/// `client` must be a live pointer returned by [`felrax_client_connect`].
/// `out_ptr` and `out_len` must point to writable output locations.
pub unsafe extern "C" fn felrax_plugin_poll_event(
    client: *mut Client,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    unsafe { plugin_event(client, None, out_ptr, out_len) }
}

#[unsafe(no_mangle)]
/// Wait up to `timeout_ms` for a plugin event.
///
/// Returns [`FELRAX_NO_MSG`] when the timeout expires. Event bytes must be
/// released with [`felrax_free`].
///
/// # Safety
/// `client` must be a live pointer returned by [`felrax_client_connect`].
/// `out_ptr` and `out_len` must point to writable output locations.
pub unsafe extern "C" fn felrax_plugin_wait_event(
    client: *mut Client,
    timeout_ms: u64,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    unsafe {
        plugin_event(
            client,
            Some(Duration::from_millis(timeout_ms)),
            out_ptr,
            out_len,
        )
    }
}

unsafe fn plugin_event(
    client: *mut Client,
    timeout: Option<Duration>,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    unsafe { plugin_sdk::reset_output(out_ptr, out_len) };
    if client.is_null() || out_ptr.is_null() || out_len.is_null() {
        plugin_sdk::set_last_error("invalid plugin event arguments");
        return FELRAX_ERR_INVALID_ARGUMENT;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let client = unsafe { &mut *client };
        match timeout {
            Some(timeout) => client.wait_event(timeout),
            None => client.poll_event(),
        }
    }));
    match result {
        Ok(Ok(Some(event))) => unsafe { plugin_sdk::write_output(event, out_ptr, out_len) },
        Ok(Ok(None)) => FELRAX_NO_MSG,
        Ok(Err(error)) => {
            plugin_sdk::set_last_error(error);
            FELRAX_ERR
        }
        Err(_) => {
            plugin_sdk::set_last_error("plugin event poll panicked");
            FELRAX_ERR_PANIC
        }
    }
}

#[unsafe(no_mangle)]
/// Decode an envelope and copy its group identifier into the caller's buffer.
///
/// # Safety
/// `envelope` must be readable for `envelope_len` bytes. `out_len` must be
/// writable. If the decoded identifier is nonempty, `out` must be writable for
/// `out_capacity` bytes.
pub unsafe extern "C" fn felrax_envelope_group_id(
    envelope: *const u8,
    envelope_len: usize,
    out: *mut u8,
    out_capacity: usize,
    out_len: *mut usize,
) -> i32 {
    if envelope.is_null() || out_len.is_null() {
        plugin_sdk::set_last_error("invalid envelope group-id arguments");
        return FELRAX_ERR_INVALID_ARGUMENT;
    }
    unsafe { *out_len = 0 };
    let bytes = unsafe { slice::from_raw_parts(envelope, envelope_len) };
    let group_id = match plugin_sdk::envelope_group_id(bytes) {
        Ok(group_id) => group_id,
        Err(error) => {
            plugin_sdk::set_last_error(error);
            return FELRAX_ERR_DECODE;
        }
    };
    if group_id.len() > out_capacity || (!group_id.is_empty() && out.is_null()) {
        plugin_sdk::set_last_error("group-id output buffer is too small or missing");
        return FELRAX_ERR_INVALID_ARGUMENT;
    }
    if !group_id.is_empty() {
        unsafe { ptr::copy_nonoverlapping(group_id.as_ptr(), out, group_id.len()) };
    }
    unsafe { *out_len = group_id.len() };
    FELRAX_OK
}

#[unsafe(no_mangle)]
/// Return the last error as a NUL-terminated string owned by the SDK.
///
/// The pointer remains valid until the next SDK call on the same thread.
pub extern "C" fn felrax_plugin_last_error() -> *const std::ffi::c_char {
    plugin_sdk::last_error()
}

#[unsafe(no_mangle)]
/// Release a client created by [`felrax_client_connect`].
///
/// # Safety
/// A non-null `client` must be a live pointer returned by
/// [`felrax_client_connect`] and must not have been closed already.
pub unsafe extern "C" fn felrax_client_close(client: *mut Client) {
    if !client.is_null() {
        drop(unsafe { Box::from_raw(client) });
    }
}

#[unsafe(no_mangle)]
/// Release a byte buffer returned by another Felrax C ABI call.
///
/// # Safety
/// `pointer` and `length` must be the exact pair returned by the SDK. Do not
/// call this function for buffers allocated by another allocator.
pub unsafe extern "C" fn felrax_free(pointer: *mut u8, length: usize) {
    unsafe { plugin_sdk::free_buffer(pointer, length) };
}
