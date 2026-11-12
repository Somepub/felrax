//! C ABI boundary for the Tauri plugin.

use std::ffi::{c_char, c_void};

pub const OK: i32 = 0;
pub const NO_MESSAGE: i32 = 1;

#[repr(C)]
pub struct Buffer {
    pub data: *mut u8,
    pub len: usize,
}

unsafe extern "C" {
    pub fn felrax_sdk_abi_version() -> u32;
    pub fn felrax_envelope_group_id(
        envelope: *const u8,
        envelope_len: usize,
        out: *mut u8,
        out_capacity: usize,
        out_len: *mut usize,
    ) -> i32;
    pub fn felrax_runtime_start_with_protocol(
        data_dir: *const c_char,
        ipc_namespace: *const c_char,
        gps: bool,
        default_protocol: u32,
    ) -> *mut c_void;
    pub fn felrax_runtime_attach_rest_transport(
        runtime: *mut c_void,
        endpoint: *const c_char,
    ) -> bool;
    pub fn felrax_runtime_attach_host_transport(
        runtime: *mut c_void,
        transport_id: *const c_char,
    ) -> bool;
    pub fn felrax_runtime_register_web_ui(
        runtime: *mut c_void,
        web_ui_id: *const c_char,
        capabilities_json: *const c_char,
    ) -> bool;
    pub fn felrax_runtime_register_plugin(
        runtime: *mut c_void,
        plugin_id: *const c_char,
        capabilities_json: *const c_char,
    ) -> bool;
    pub fn felrax_runtime_deliver_inbound(
        runtime: *mut c_void,
        envelope: *const u8,
        envelope_len: usize,
        source: u32,
    ) -> bool;
    pub fn felrax_runtime_deliver_tak_cot(
        runtime: *mut c_void,
        cot: *const u8,
        cot_len: usize,
    ) -> i32;
    pub fn felrax_runtime_report_replay_status(
        runtime: *mut c_void,
        active: bool,
        scanned: u64,
        total: u64,
    ) -> bool;
    pub fn felrax_runtime_detach_host_transport(runtime: *mut c_void);
    pub fn felrax_runtime_wait_outbound(
        runtime: *mut c_void,
        timeout_ms: u64,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
    ) -> i32;
    pub fn felrax_runtime_wait_notification(runtime: *mut c_void, timeout_ms: u64) -> Buffer;
    pub fn felrax_runtime_set_transport_connected(
        runtime: *mut c_void,
        connected: bool,
        detail: *const c_char,
    ) -> bool;
    pub fn felrax_runtime_power_snapshot(runtime: *mut c_void) -> Buffer;
    pub fn felrax_runtime_request(
        runtime: *mut c_void,
        request: *const u8,
        request_len: usize,
    ) -> Buffer;
    pub fn felrax_runtime_wait_event(
        runtime: *mut c_void,
        session_id: u64,
        timeout_ms: u64,
    ) -> Buffer;
    pub fn felrax_runtime_last_error() -> *const c_char;
    pub fn felrax_runtime_stop(runtime: *mut c_void);
    pub fn felrax_buffer_free(buffer: Buffer);
    pub fn felrax_free(data: *mut u8, len: usize);
    pub fn felrax_native_ui_abi_version() -> u32;
    pub fn felrax_native_ui_abi_fingerprint() -> *const c_char;
    pub fn felrax_native_ui_create(
        runtime: *mut c_void,
        egui_context: *const c_void,
        render_state: *const c_void,
        top_inset: f32,
    ) -> *mut c_void;
    pub fn felrax_native_ui_render(native_ui: *mut c_void, egui_ui: *mut c_void) -> bool;
    pub fn felrax_native_ui_destroy(native_ui: *mut c_void);
}
