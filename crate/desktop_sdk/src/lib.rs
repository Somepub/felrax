use std::{ptr, slice};

use felrax_core::plugin::ipc::ClientInner;
use log::{debug, error};

pub const FELRAX_OK: i32 = 0;
pub const FELRAX_NO_MSG: i32 = 1;
pub const FELRAX_ERR: i32 = -1;

static INIT_LOGGER: std::sync::Once = std::sync::Once::new();

// C FFI boundary, compiles to the DLL/so that plugins link against.
// Exposes felrax_client_connect/send/poll/close/free.
// Wraps ClientInner behind an opaque *mut Client pointer.
#[repr(C)]
pub struct Client {
    inner: ClientInner,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_client_connect(
    endpoint: *const u8,
    endpoint_len: usize,
) -> *mut Client {
    init_logger();
    let ep: Option<&str> = if endpoint.is_null() || endpoint_len == 0 {
        None
    } else {
        unsafe {
            let bytes = slice::from_raw_parts(endpoint, endpoint_len);
            std::str::from_utf8(bytes).ok()
        }
    };
    debug!("Connecting to endpoint: {:?}", ep);
    match ClientInner::connect(ep) {
        Ok(inner) => Box::into_raw(Box::new(Client { inner })),
        Err(e) => {
            error!("ClientInner::connect failed: {}", e);
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_client_send(
    client: *mut Client,
    in_ptr: *const u8,
    in_len: usize,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    if client.is_null() || in_ptr.is_null() || out_ptr.is_null() || out_len.is_null() {
        return FELRAX_ERR;
    }

    unsafe {
        let result = std::panic::catch_unwind(|| {
            let c = &mut (*client).inner;
            let msg = slice::from_raw_parts(in_ptr, in_len);
            c.send_command(msg)
        });

        match result {
            Ok(Ok(ack)) => {
                let boxed: Box<[u8]> = ack.into_boxed_slice();
                *out_len = boxed.len();
                *out_ptr = Box::into_raw(boxed) as *mut u8;
                FELRAX_OK
            }
            Ok(Err(e)) => {
                error!("send_command error: {}", e);
                FELRAX_ERR
            }
            Err(_) => {
                error!("panic in send_command (caught)");
                FELRAX_ERR
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn felrax_client_poll_event(
    client: *mut Client,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    if client.is_null() || out_ptr.is_null() || out_len.is_null() {
        return FELRAX_ERR;
    }

    unsafe {
        let result = std::panic::catch_unwind(|| {
            let c = &mut (*client).inner;
            c.poll_event()
        });

        match result {
            Ok(Ok(Some(evt_bytes))) => {
                debug!("Received from endpoint: {:?}", evt_bytes);
                let boxed: Box<[u8]> = evt_bytes.into_boxed_slice();
                let len = boxed.len();
                let p = Box::into_raw(boxed) as *mut u8;
                *out_ptr = p;
                *out_len = len;
                FELRAX_OK
            }
            Ok(Ok(None)) => FELRAX_NO_MSG,
            Ok(Err(e)) => {
                error!("poll_event error: {}", e);
                FELRAX_ERR
            }
            Err(_) => {
                error!("panic in poll_event (caught)");
                FELRAX_ERR
            }
        }
    }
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
    if p.is_null() || len == 0 {
        return;
    }

    let raw = ptr::slice_from_raw_parts_mut(p, len);
    unsafe {
        drop(Box::<[u8]>::from_raw(raw));
    }
}

fn init_logger() {
    INIT_LOGGER.call_once(|| {
        let _ = env_logger::builder().is_test(false).try_init();
    });
}
