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
        let class = platform::jni::find_app_class(env, "ee.felrax.android.ProfileProtection")?;
        let input = env
            .byte_array_from_slice(bytes)
            .map_err(|error| format!("{method}: unable to allocate input: {error:?}"))?;
        let input = JObject::from(input);
        let output = env
            .call_static_method(class, method, "([B)[B", &[JValue::Object(&input)])
            .map_err(|error| format!("{method} failed: {error:?}"))?
            .l()
            .map_err(|error| format!("{method} returned invalid data: {error:?}"))?;

        if output.is_null() {
            return Err(format!("{method} returned null"));
        }

        env.convert_byte_array(JByteArray::from(output))
            .map_err(|error| format!("{method}: unable to read output: {error:?}"))
    })
}
