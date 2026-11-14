//! Invitation import and export for platform services.

use crate::platform::jni as android_jni;
use jni::{
    Env,
    objects::{JObject, JString, JValue},
    signature::RuntimeMethodSignature,
    strings::JNIString,
};

pub fn camera_available() -> bool {
    android_jni::with_activity(|env, activity| {
        env.call_method(
            activity,
            jni::jni_str!("hasQrCamera"),
            jni::jni_sig!("()Z"),
            &[],
        )
        .map_err(|error| format!("FelraxActivity.hasQrCamera failed: {error:?}"))?
        .z()
        .map_err(|error| format!("FelraxActivity.hasQrCamera returned invalid value: {error:?}"))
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
            jni::jni_str!("saveEncfxFile"),
            jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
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

pub fn open_map_source_file() -> Result<(), String> {
    android_jni::with_context(|env, context| {
        let class = android_jni::find_app_class(env, "ee.felrax.android.FelraxLocalTilePicker")?;
        env.call_static_method(
            class,
            jni::jni_str!("openMaps"),
            jni::jni_sig!("(Landroid/content/Context;)V"),
            &[JValue::Object(&context)],
        )
        .map_err(|error| format!("Unable to open map source picker: {error:?}"))?;
        Ok(())
    })
}

pub fn poll_map_source_selection() -> Option<Result<Option<String>, String>> {
    let result = android_jni::with_env(|env| {
        let class = android_jni::find_app_class(env, "ee.felrax.android.FelraxLocalTilePicker")?;
        let value = env
            .call_static_method(
                class,
                jni::jni_str!("pollMapSourceResult"),
                jni::jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .map_err(|error| format!("Unable to poll map source picker: {error:?}"))?
            .l()
            .map_err(|error| error.to_string())?;
        if value.is_null() {
            return Ok(None);
        }
        let value = env
            .cast_local::<JString>(value)
            .map_err(|error| error.to_string())?
            .try_to_string(env)
            .map_err(|error| error.to_string())?;
        Ok(Some(value))
    });
    match result {
        Ok(None) => None,
        Ok(Some(value)) if value == "cancelled" => Some(Ok(None)),
        Ok(Some(value)) => Some(parse_picker_result(value).map(Some)),
        Err(error) => Some(Err(error)),
    }
}

pub fn open_local_tile_file(extensions: &str) -> Result<(), String> {
    android_jni::with_context(|env, context| {
        let class = android_jni::find_app_class(env, "ee.felrax.android.FelraxLocalTilePicker")?;
        let extensions = JObject::from(
            env.new_string(extensions)
                .map_err(|error| format!("new_string(tile extensions) failed: {error:?}"))?,
        );
        let args = [JValue::Object(&context), JValue::Object(&extensions)];
        if let Err(error) = env.call_static_method(
            class,
            jni::jni_str!("openFile"),
            jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;)V"),
            &args,
        ) {
            let detail = take_java_exception_message(env)
                .map(|message| format!(": {message}"))
                .unwrap_or_default();
            return Err(format!(
                "FelraxLocalTilePicker.openFile failed: {error:?}{detail}"
            ));
        }
        Ok(())
    })
}

pub fn open_image_file() -> Result<(), String> {
    call_image_helper("open")
}

pub fn capture_image_file() -> Result<(), String> {
    call_image_helper("capture").map_err(|error| {
        log::error!("Android captureImageFile failed: {error}");
        error
    })
}

pub fn poll_image_file_selection() -> Option<Result<String, String>> {
    let value = android_jni::with_env(|env| {
        let class = android_jni::find_app_class(env, "ee.felrax.android.FelraxImageCapture")?;
        let object = env
            .call_static_method(
                class,
                jni::jni_str!("pollResult"),
                jni::jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .map_err(|error| format!("FelraxImageCapture.pollResult failed: {error:?}"))?
            .l()
            .map_err(|error| {
                format!("FelraxImageCapture.pollResult returned invalid value: {error:?}")
            })?;
        if object.is_null() {
            return Ok(None);
        }
        let value: String = env
            .cast_local::<JString>(object)
            .map_err(|error| {
                format!("FelraxImageCapture.pollResult returned a non-string: {error:?}")
            })?
            .try_to_string(env)
            .map_err(|error| format!("FelraxImageCapture.pollResult string failed: {error:?}"))?;
        Ok(Some(value))
    });

    let value = match value {
        Ok(Some(value)) => value,
        Ok(None) => return None,
        Err(error) => {
            log::error!("Android image picker result failed: {error}");
            return Some(Err(error));
        }
    };

    Some(parse_picker_result(value))
}

pub fn open_xyz_tile_directory() -> Result<(), String> {
    android_jni::with_context(|env, context| {
        let class = android_jni::find_app_class(env, "ee.felrax.android.FelraxLocalTilePicker")?;
        let args = [JValue::Object(&context)];
        if let Err(error) = env.call_static_method(
            class,
            jni::jni_str!("openDirectory"),
            jni::jni_sig!("(Landroid/content/Context;)V"),
            &args,
        ) {
            let detail = take_java_exception_message(env)
                .map(|message| format!(": {message}"))
                .unwrap_or_default();
            return Err(format!(
                "FelraxLocalTilePicker.openDirectory failed: {error:?}{detail}"
            ));
        }
        Ok(())
    })
}

pub fn poll_local_tile_selection() -> Option<Result<String, String>> {
    let value = android_jni::with_env(|env| {
        let class = android_jni::find_app_class(env, "ee.felrax.android.FelraxLocalTilePicker")?;
        let object = env
            .call_static_method(
                class,
                jni::jni_str!("pollResult"),
                jni::jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .map_err(|error| format!("FelraxLocalTilePicker.pollResult failed: {error:?}"))?
            .l()
            .map_err(|error| {
                format!("FelraxLocalTilePicker.pollResult returned invalid value: {error:?}")
            })?;
        if object.is_null() {
            return Ok(None);
        }
        let value: String = env
            .cast_local::<JString>(object)
            .map_err(|error| {
                format!("FelraxLocalTilePicker.pollResult returned a non-string: {error:?}")
            })?
            .try_to_string(env)
            .map_err(|error| {
                format!("FelraxLocalTilePicker.pollResult string failed: {error:?}")
            })?;
        Ok(Some(value))
    });
    match value {
        Ok(None) => None,
        Ok(Some(value)) if value == "cancelled" => None,
        Ok(Some(value)) => Some(parse_picker_result(value)),
        Err(error) => {
            log::error!("Android local tile picker result failed: {error}");
            Some(Err(error))
        }
    }
}

pub fn read_xyz_tile(tree_uri: &str, z: u32, x: u32, y: u32) -> Result<Option<Vec<u8>>, String> {
    android_jni::with_context(|env, context| {
        let class = android_jni::find_app_class(env, "ee.felrax.android.FelraxLocalTilePicker")?;
        let tree_uri = JObject::from(
            env.new_string(tree_uri)
                .map_err(|error| format!("new_string(tile tree URI) failed: {error:?}"))?,
        );
        let args = [
            JValue::Object(&context),
            JValue::Object(&tree_uri),
            JValue::Int(z as i32),
            JValue::Int(x as i32),
            JValue::Int(y as i32),
        ];
        let bytes = env
            .call_static_method(
                class,
                jni::jni_str!("readXyzTile"),
                jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;III)[B"),
                &args,
            )
            .map_err(|error| format!("FelraxLocalTilePicker.readXyzTile failed: {error:?}"))?
            .l()
            .map_err(|error| format!("readXyzTile returned invalid value: {error:?}"))?;
        if bytes.is_null() {
            return Ok(None);
        }
        let bytes = env
            .cast_local::<::jni::objects::JByteArray>(bytes)
            .map_err(|error| format!("readXyzTile returned a non-byte-array: {error:?}"))?;
        env.convert_byte_array(&bytes)
            .map(Some)
            .map_err(|error| format!("readXyzTile byte conversion failed: {error:?}"))
    })
}

pub fn read_xyz_tile_metadata(tree_uri: &str) -> Result<Option<String>, String> {
    android_jni::with_context(|env, context| {
        let class = android_jni::find_app_class(env, "ee.felrax.android.FelraxLocalTilePicker")?;
        let tree_uri = JObject::from(
            env.new_string(tree_uri)
                .map_err(|error| format!("new_string(tile tree URI) failed: {error:?}"))?,
        );
        let value = env
            .call_static_method(
                class,
                jni::jni_str!("readXyzTileMetadata"),
                jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&context), JValue::Object(&tree_uri)],
            )
            .map_err(|error| {
                format!("FelraxLocalTilePicker.readXyzTileMetadata failed: {error:?}")
            })?
            .l()
            .map_err(|error| format!("readXyzTileMetadata returned invalid value: {error:?}"))?;
        if value.is_null() {
            return Ok(None);
        }
        env.cast_local::<JString>(value)
            .map_err(|error| format!("readXyzTileMetadata returned a non-string: {error:?}"))?
            .try_to_string(env)
            .map(Some)
            .map_err(|error| format!("readXyzTileMetadata string failed: {error:?}"))
    })
}

fn call_void(name: &str, signature: &str, args: &[JValue<'_>]) -> Result<(), String> {
    android_jni::with_activity(|env, activity| {
        let display_name = name.to_owned();
        let name = JNIString::from(name);
        let signature = RuntimeMethodSignature::from_str(signature).map_err(|error| {
            format!("FelraxActivity.{display_name} signature invalid: {error:?}")
        })?;
        if let Err(error) = env.call_method(activity, &name, signature.method_signature(), args) {
            let detail = take_java_exception_message(env)
                .map(|message| format!(": {message}"))
                .unwrap_or_default();
            return Err(format!(
                "FelraxActivity.{display_name} failed: {error:?}{detail}"
            ));
        }
        Ok(())
    })
}

fn call_image_helper(method: &str) -> Result<(), String> {
    android_jni::with_context(|env, context| {
        let class = android_jni::find_app_class(env, "ee.felrax.android.FelraxImageCapture")?;
        let args = [JValue::Object(&context)];
        let method_name = match method {
            "open" => jni::jni_str!("open"),
            "capture" => jni::jni_str!("capture"),
            _ => return Err(format!("Unknown FelraxImageCapture method: {method}")),
        };
        if let Err(error) = env.call_static_method(
            class,
            method_name,
            jni::jni_sig!("(Landroid/content/Context;)V"),
            &args,
        ) {
            let detail = take_java_exception_message(env)
                .map(|message| format!(": {message}"))
                .unwrap_or_default();
            return Err(format!(
                "FelraxImageCapture.{method} failed: {error:?}{detail}"
            ));
        }
        Ok(())
    })
}

fn take_java_exception_message(env: &mut Env<'_>) -> Option<String> {
    if !env.exception_check() {
        return None;
    }
    let exception = env.exception_occurred()?;
    env.exception_clear();
    let message = env
        .call_method(
            &exception,
            jni::jni_str!("toString"),
            jni::jni_sig!("()Ljava/lang/String;"),
            &[],
        )
        .ok()?
        .l()
        .ok()?;
    if message.is_null() {
        return None;
    }
    env.cast_local::<JString>(message)
        .ok()?
        .try_to_string(env)
        .ok()
}

fn poll_result(method: &str) -> Option<Result<String, String>> {
    let value = android_jni::with_activity(|env, activity| {
        let method_name = match method {
            "pollQrScanResult" => jni::jni_str!("pollQrScanResult"),
            "pollEncfxImportResult" => jni::jni_str!("pollEncfxImportResult"),
            "pollTakFileSelectionResult" => jni::jni_str!("pollTakFileSelectionResult"),
            "pollEncfxExportResult" => jni::jni_str!("pollEncfxExportResult"),
            _ => return Err(format!("Unknown FelraxActivity result method: {method}")),
        };
        let object = env
            .call_method(
                activity,
                method_name,
                jni::jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .map_err(|error| format!("FelraxActivity.{method} failed: {error:?}"))?
            .l()
            .map_err(|error| {
                format!("FelraxActivity.{method} returned invalid value: {error:?}")
            })?;
        if object.is_null() {
            return Ok(None);
        }
        let value: String = env
            .cast_local::<JString>(object)
            .map_err(|error| format!("FelraxActivity.{method} returned a non-string: {error:?}"))?
            .try_to_string(env)
            .map_err(|error| format!("FelraxActivity.{method} string failed: {error:?}"))?;
        Ok(Some(value))
    })
    .ok()
    .flatten()?;

    Some(parse_picker_result(value))
}

fn parse_picker_result(value: String) -> Result<String, String> {
    value
        .strip_prefix("error:")
        .map_or_else(|| Ok(value.clone()), |error| Err(error.to_owned()))
}
