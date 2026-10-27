use crate::platform::jni as android_jni;
use ::jni::objects::{JObject, JString, JValue};

pub fn camera_available() -> bool {
    android_jni::with_activity(|env, activity| {
        env.call_method(activity, "hasQrCamera", "()Z", &[])
            .map_err(|error| format!("FelraxActivity.hasQrCamera failed: {error:?}"))?
            .z()
            .map_err(|error| {
                format!("FelraxActivity.hasQrCamera returned invalid value: {error:?}")
            })
    })
    .unwrap_or(false)
}

pub fn start_qr_scan() -> Result<(), String> {
    call_void("startQrScan", "()V", &[])
}

pub fn open_encfx_file() -> Result<(), String> {
    call_void("openEncfxFile", "()V", &[])
}

pub fn open_tak_file() -> Result<(), String> {
    call_void("openTakFile", "()V", &[])
}

pub fn save_encfx_file(name: &str, contents: &str) -> Result<(), String> {
    android_jni::with_activity(|env, activity| {
        let name = env
            .new_string(name)
            .map_err(|error| format!("new_string(export name) failed: {error:?}"))?;
        let contents = env
            .new_string(contents)
            .map_err(|error| format!("new_string(export contents) failed: {error:?}"))?;
        let name = JObject::from(name);
        let contents = JObject::from(contents);
        env.call_method(
            activity,
            "saveEncfxFile",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&name), JValue::Object(&contents)],
        )
        .map_err(|error| format!("FelraxActivity.saveEncfxFile failed: {error:?}"))?;
        Ok(())
    })
}

pub fn poll_qr_scan() -> Option<Result<String, String>> {
    poll_result("pollQrScanResult")
}

pub fn poll_file_import() -> Option<Result<String, String>> {
    poll_result("pollEncfxImportResult")
}

pub fn poll_tak_file_selection() -> Option<Result<String, String>> {
    poll_result("pollTakFileSelectionResult")
}

pub fn poll_file_export() -> Option<Result<String, String>> {
    poll_result("pollEncfxExportResult")
}

pub fn open_local_tile_file(extensions: &str) -> Result<(), String> {
    android_jni::with_activity(|env, activity| {
        let extensions = JObject::from(
            env.new_string(extensions)
                .map_err(|error| format!("new_string(tile extensions) failed: {error:?}"))?,
        );
        env.call_method(
            activity,
            "openLocalTileFile",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&extensions)],
        )
        .map_err(|error| format!("FelraxActivity.openLocalTileFile failed: {error:?}"))?;
        Ok(())
    })
}

pub fn open_image_file() -> Result<(), String> {
    call_void("openImageFile", "()V", &[])
}

pub fn capture_image_file() -> Result<(), String> {
    call_void("captureImageFile", "()V", &[])
}

pub fn poll_image_file_selection() -> Option<Result<String, String>> {
    poll_result("pollImageFileSelectionResult")
}

pub fn open_xyz_tile_directory() -> Result<(), String> {
    call_void("openXyzTileDirectory", "()V", &[])
}

pub fn poll_local_tile_selection() -> Option<Result<String, String>> {
    poll_result("pollLocalTileSelectionResult")
}

pub fn read_xyz_tile(tree_uri: &str, z: u32, x: u32, y: u32) -> Result<Option<Vec<u8>>, String> {
    android_jni::with_activity(|env, activity| {
        let tree_uri = JObject::from(
            env.new_string(tree_uri)
                .map_err(|error| format!("new_string(tile tree URI) failed: {error:?}"))?,
        );
        let bytes = env
            .call_method(
                activity,
                "readXyzTile",
                "(Ljava/lang/String;III)[B",
                &[
                    JValue::Object(&tree_uri),
                    JValue::Int(z as i32),
                    JValue::Int(x as i32),
                    JValue::Int(y as i32),
                ],
            )
            .map_err(|error| format!("FelraxActivity.readXyzTile failed: {error:?}"))?
            .l()
            .map_err(|error| format!("readXyzTile returned invalid value: {error:?}"))?;
        if bytes.is_null() {
            return Ok(None);
        }
        env.convert_byte_array(&::jni::objects::JByteArray::from(bytes))
            .map(Some)
            .map_err(|error| format!("readXyzTile byte conversion failed: {error:?}"))
    })
}

fn call_void(name: &str, signature: &str, args: &[JValue<'_, '_>]) -> Result<(), String> {
    android_jni::with_activity(|env, activity| {
        env.call_method(activity, name, signature, args)
            .map_err(|error| format!("FelraxActivity.{name} failed: {error:?}"))?;
        Ok(())
    })
}

fn poll_result(method: &str) -> Option<Result<String, String>> {
    let value = android_jni::with_activity(|env, activity| {
        let object = env
            .call_method(activity, method, "()Ljava/lang/String;", &[])
            .map_err(|error| format!("FelraxActivity.{method} failed: {error:?}"))?
            .l()
            .map_err(|error| {
                format!("FelraxActivity.{method} returned invalid value: {error:?}")
            })?;
        if object.is_null() {
            return Ok(None);
        }
        let value: String = env
            .get_string(&JString::from(object))
            .map_err(|error| format!("FelraxActivity.{method} string failed: {error:?}"))?
            .into();
        Ok(Some(value))
    })
    .ok()
    .flatten()?;

    Some(
        value
            .strip_prefix("error:")
            .map_or_else(|| Ok(value.clone()), |error| Err(error.to_owned())),
    )
}
