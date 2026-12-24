//! Android secure credential storage.

use crate::platform;
use jni::objects::{JByteArray, JObject, JValue};

pub(super) fn protect(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    call_helper("protect", plaintext)
}

pub(super) fn unprotect(protected: &[u8]) -> Result<Vec<u8>, String> {
    call_helper("unprotect", protected)
}

fn call_helper(method: &str, bytes: &[u8]) -> Result<Vec<u8>, String> {
    platform::jni::with_env(|env| {
        let class = platform::jni::find_app_class(env, "ee.felrax.runtime.ProfileProtection")?;
        let input = env
            .byte_array_from_slice(bytes)
            .map_err(|error| format!("{method}: unable to allocate input: {error:?}"))?;
        let input = JObject::from(input);
        let method_name = match method {
            "protect" => jni::jni_str!("protect"),
            "unprotect" => jni::jni_str!("unprotect"),
            _ => return Err(format!("Unknown ProfileProtection method: {method}")),
        };
        let output = env
            .call_static_method(
                class,
                method_name,
                jni::jni_sig!("([B)[B"),
                &[JValue::Object(&input)],
            )
            .map_err(|error| format!("{method} failed: {error:?}"))?
            .l()
            .map_err(|error| format!("{method} returned invalid data: {error:?}"))?;

        if output.is_null() {
            return Err(format!("{method} returned null"));
        }

        let output = env
            .cast_local::<JByteArray>(output)
            .map_err(|error| format!("{method} returned a non-byte-array: {error:?}"))?;
        env.convert_byte_array(output)
            .map_err(|error| format!("{method}: unable to read output: {error:?}"))
    })
}
