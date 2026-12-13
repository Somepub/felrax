use super::camera_state;
use crate::{
    camera::{VideoCodec, push_preview_nal},
    platform::jni::{with_env, with_unowned_env},
};
use jni::{
    EnvUnowned,
    objects::{JByteArray, JClass},
};
use std::sync::Arc;
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_pushPreviewNal(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    nal: jni::objects::JByteArray,
) {
    let bytes = with_unowned_env(&mut env, |env| env.convert_byte_array(&nal));
    push_preview_nal(bytes);
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_storeDecoderClass(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    cls: JClass,
) {
    let class = with_unowned_env(&mut env, |env| env.new_global_ref(cls));
    if !class.is_null() {
        log::info!("HardwareDecoder class stored");
        if let Ok(mut state) = camera_state().lock() {
            state.decoder_class = Some(Arc::new(class));
        }
    } else {
        log::error!("storeDecoderClass: new_global_ref failed");
    }
}

#[cfg(target_os = "android")]
pub fn hw_decoder_create(width: i32, height: i32, codec: VideoCodec) -> i64 {
    let cls = match camera_state()
        .lock()
        .ok()
        .and_then(|state| state.decoder_class.clone())
    {
        Some(c) => c,
        None => {
            log::error!("hw_decoder: class not stored");
            return 0;
        }
    };
    with_env(|env| {
        Ok(
            match env.call_static_method(
                &*cls,
                jni::jni_str!("create"),
                jni::jni_sig!("(III)J"),
                &[width.into(), height.into(), (codec as i32).into()],
            ) {
                Ok(v) => v.j().unwrap_or(0),
                Err(e) => {
                    log::error!("hw_decoder: create failed: {e}");
                    0
                }
            },
        )
    })
    .unwrap_or(0)
}

#[cfg(target_os = "android")]
pub fn hw_decoder_push(handle: i64, nal: &[u8]) -> bool {
    let cls = match camera_state()
        .lock()
        .ok()
        .and_then(|state| state.decoder_class.clone())
    {
        Some(c) => c,
        None => return false,
    };
    with_env(|env| {
        let jnal = match env.byte_array_from_slice(nal) {
            Ok(a) => a,
            Err(_) => return Ok(false),
        };
        Ok(
            match env.call_static_method(
                &*cls,
                jni::jni_str!("pushFrame"),
                jni::jni_sig!("(J[B)Z"),
                &[handle.into(), (&jnal).into()],
            ) {
                Ok(v) => v.z().unwrap_or(false),
                Err(_) => false,
            },
        )
    })
    .unwrap_or(false)
}

#[cfg(target_os = "android")]
pub fn hw_decoder_pull(handle: i64) -> Option<Vec<u8>> {
    let cls = camera_state()
        .lock()
        .ok()
        .and_then(|state| state.decoder_class.clone())?;
    with_env(|env| {
        let result = match env.call_static_method(
            &*cls,
            jni::jni_str!("pullFrame"),
            jni::jni_sig!("(J)[B"),
            &[handle.into()],
        ) {
            Ok(result) => result,
            Err(_) => return Ok(None),
        };
        let obj = match result.l() {
            Ok(obj) => obj,
            Err(_) => return Ok(None),
        };
        let arr = match env.cast_local::<JByteArray>(obj) {
            Ok(arr) => arr,
            Err(_) => return Ok(None),
        };
        Ok(env.convert_byte_array(arr).ok())
    })
    .ok()
    .flatten()
}

#[cfg(target_os = "android")]
pub fn hw_decoder_failed(handle: i64) -> bool {
    let cls = match camera_state()
        .lock()
        .ok()
        .and_then(|state| state.decoder_class.clone())
    {
        Some(c) => c,
        None => return true,
    };
    with_env(|env| {
        Ok(
            match env.call_static_method(
                &*cls,
                jni::jni_str!("isFailed"),
                jni::jni_sig!("(J)Z"),
                &[handle.into()],
            ) {
                Ok(value) => value.z().unwrap_or(true),
                Err(error) => {
                    log::error!("hw_decoder: failure-state query failed: {error}");
                    true
                }
            },
        )
    })
    .unwrap_or(true)
}

#[cfg(target_os = "android")]
pub fn hw_decoder_mark_failed(handle: i64) {
    let cls = match camera_state()
        .lock()
        .ok()
        .and_then(|state| state.decoder_class.clone())
    {
        Some(c) => c,
        None => return,
    };
    let _ = with_env(|env| {
        let _ = env.call_static_method(
            &*cls,
            jni::jni_str!("markFailed"),
            jni::jni_sig!("(J)V"),
            &[handle.into()],
        );
        Ok(())
    });
}

#[cfg(target_os = "android")]
pub fn hw_decoder_release(handle: i64) {
    let cls = match camera_state()
        .lock()
        .ok()
        .and_then(|state| state.decoder_class.clone())
    {
        Some(c) => c,
        None => return,
    };
    let _ = with_env(|env| {
        let _ = env.call_static_method(
            &*cls,
            jni::jni_str!("release"),
            jni::jni_sig!("(J)V"),
            &[handle.into()],
        );
        Ok(())
    });
}

#[cfg(target_os = "android")]
pub fn nv12_to_rgba(yuv: &[u8], width: usize, height: usize) -> Vec<u8> {
    let y_size = width * height;
    let mut rgba = vec![0u8; y_size * 4];
    for row in 0..height {
        let y_row = row * width;
        let uv_row = y_size + (row / 2) * width;
        let out_row = y_row * 4;
        for col in 0..width {
            let y = yuv[y_row + col] as i32;
            let uv_idx = uv_row + (col & !1);
            let u = yuv[uv_idx] as i32 - 128;
            let v = yuv[uv_idx + 1] as i32 - 128;
            let y1 = y - 16;
            let r = ((298 * y1 + 409 * v + 128) >> 8).clamp(0, 255) as u8;
            let g = ((298 * y1 - 100 * u - 208 * v + 128) >> 8).clamp(0, 255) as u8;
            let b = ((298 * y1 + 516 * u + 128) >> 8).clamp(0, 255) as u8;
            let out = out_row + col * 4;
            rgba[out] = r;
            rgba[out + 1] = g;
            rgba[out + 2] = b;
            rgba[out + 3] = 255;
        }
    }
    rgba
}
