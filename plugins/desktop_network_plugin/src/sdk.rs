use anyhow::Context as _;
use anyhow::anyhow;
use libloading::{Library, Symbol};

use std::ffi::c_void;
const FELRAX_OK: i32 = 0;
const FELRAX_NO_MSG: i32 = 1;

type FelraxFreeFn = unsafe extern "C" fn(*mut u8, usize);
type FelraxConnectFn = unsafe extern "C" fn(*const u8, usize) -> *mut c_void;
type FelraxSendFn =
    unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut *mut u8, *mut usize) -> i32;
type FelraxPollFn = unsafe extern "C" fn(*mut c_void, *mut *mut u8, *mut usize) -> i32;
type FelraxCloseFn = unsafe extern "C" fn(*mut c_void);

pub struct FelraxSdk {
    _lib: Library,
    h: *mut c_void,
    pub free_fn: FelraxFreeFn,
    pub send_fn: FelraxSendFn,
    pub poll_fn: FelraxPollFn,
    pub close_fn: FelraxCloseFn,
}

impl Drop for FelraxSdk {
    fn drop(&mut self) {
        unsafe { (self.close_fn)(self.h) };
    }
}

impl FelraxSdk {
    pub fn load_and_connect(
        dll_path: Option<&str>,
        endpoint: Option<&str>,
    ) -> anyhow::Result<Self> {
        let lib_path = dll_path.ok_or_else(|| {
            anyhow!("FELRAX_SDK_PATH not set (must point to felrax_desktop_sdk.dll / .so)")
        })?;

        let lib = unsafe { Library::new(lib_path) }
            .with_context(|| format!("failed to load sdk library: {}", lib_path))?;

        // extract raw fn pointers in a separate scope
        let (connect_fn, send_fn, poll_fn, free_fn, close_fn) = unsafe {
            let connect: Symbol<FelraxConnectFn> = lib.get(b"felrax_client_connect\0")?;
            let send: Symbol<FelraxSendFn> = lib.get(b"felrax_client_send\0")?;
            let poll: Symbol<FelraxPollFn> = lib.get(b"felrax_client_poll_event\0")?;
            let free: Symbol<FelraxFreeFn> = lib.get(b"felrax_free\0")?;
            let close: Symbol<FelraxCloseFn> = lib.get(b"felrax_client_close\0")?;

            (*connect, *send, *poll, *free, *close)
        };

        let (ep_ptr, ep_len, _ep_buf) = if let Some(ep) = endpoint {
            let b = ep.as_bytes().to_vec();
            (b.as_ptr(), b.len(), Some(b))
        } else {
            (std::ptr::null(), 0, None)
        };

        let h = unsafe { connect_fn(ep_ptr, ep_len) };
        if h.is_null() {
            return Err(anyhow!("felrax_client_connect returned null"));
        }

        Ok(Self {
            _lib: lib,
            h,
            free_fn,
            send_fn,
            poll_fn,
            close_fn,
        })
    }
}
