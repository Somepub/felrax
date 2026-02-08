use crate::plugin::get_host_bus;
use android_activity::AndroidApp;
use jni::{
    JNIEnv, JavaVM,
    errors::Error as JniError,
    objects::{GlobalRef, JByteArray, JClass, JObject, JObjectArray, JString, JValue},
    sys::jbyteArray,
};

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_PluginNative_sendMessage(
    mut env: JNIEnv,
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
    mut env: JNIEnv,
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
