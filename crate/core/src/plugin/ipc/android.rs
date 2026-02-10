use crate::plugin::get_host_bus;
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass},
    sys::jbyteArray,
};
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;

// Android JNI bridge for plugins - Java calls into Rust to submit commands and poll events.
// Routes requests to the global host PluginBus and returns byte arrays.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_PluginNative_sendMessage(
    env: JNIEnv,
    _class: JClass,
    _bus_handle: i64,
    bytes: JByteArray,
) -> jbyteArray {
    let in_bytes = match env.convert_byte_array(bytes) {
        Ok(v) => v,
        Err(_) => return std::ptr::null_mut(),
    };

    let out = get_host_bus().submit_message(&in_bytes);

    match env.byte_array_from_slice(&out) {
        Ok(arr) => arr.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_PluginNative_pollEvent(
    env: JNIEnv,
    _class: JClass,
    _bus_handle: i64,
) -> jbyteArray {
    let res = catch_unwind(AssertUnwindSafe(|| {
        let Some(out) = get_host_bus().try_poll_event_bytes() else {
            return std::ptr::null_mut();
        };
        match env.byte_array_from_slice(&out) {
            Ok(arr) => arr.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    }));

    res.unwrap_or(std::ptr::null_mut())
}
