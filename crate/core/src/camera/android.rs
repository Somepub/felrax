use jni::{
    JNIEnv,
    objects::{GlobalRef, JClass, JObject, JString, JValue},
    sys::{jbyteArray, jint},
};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{CameraFrame, push_frame};

// Must match the address used by the network plugin.
pub const GRPC_HOST: &str = "212.227.39.208";
pub const GRPC_PORT: i32 = 50051;

static FRAME_SEQ: AtomicU64 = AtomicU64::new(0);

/// JNI entry point — Kotlin calls this with each JPEG frame.
/// Matches `ee.felrax.android.CameraJni.onCameraFrame`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraJni_onCameraFrame(
    mut env: JNIEnv,
    _class: JClass,
    stream_uid_jstr: JString,
    jpeg_bytes: jbyteArray,
    width: jint,
    height: jint,
) {
    let stream_uid: String = match env.get_string(&stream_uid_jstr) {
        Ok(s) => s.into(),
        Err(_) => return,
    };
    let jpeg_data =
        match env.convert_byte_array(unsafe { jni::objects::JByteArray::from_raw(jpeg_bytes) }) {
            Ok(v) => v,
            Err(_) => return,
        };
    let frame_seq = FRAME_SEQ.fetch_add(1, Ordering::Relaxed);
    push_frame(CameraFrame {
        stream_uid,
        jpeg_data,
        width: width as u32,
        height: height as u32,
        frame_seq,
    });
}

/// Called from Rust UI when the user taps "Start broadcasting".
pub fn start_capture(stream_uid: &str) {
    if let Err(e) = call_capture("start", Some(stream_uid)) {
        log::error!("camera start_capture: {e}");
    }
}

/// Called from Rust UI when the user taps "Stop broadcasting".
pub fn stop_capture() {
    if let Err(e) = call_capture("stop", None) {
        log::error!("camera stop_capture: {e}");
    }
}

fn call_capture(method: &str, stream_uid: Option<&str>) -> Result<(), String> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{e:?}"))?;
    let mut env = vm.attach_current_thread().map_err(|e| format!("{e:?}"))?;
    let activity = unsafe { JObject::from_raw(ctx.context() as jni::sys::jobject) };
    let activity = env.new_global_ref(activity).map_err(|e| format!("{e:?}"))?;

    let cls = load_class(&mut env, &activity, "ee.felrax.android.CameraCapture")?;

    match stream_uid {
        Some(uid) => {
            let uid_jstr = env.new_string(uid).map_err(|e| format!("{e:?}"))?;
            let host_jstr = env.new_string(GRPC_HOST).map_err(|e| format!("{e:?}"))?;
            env.call_static_method(
                JClass::from(cls),
                method,
                "(Landroid/content/Context;Ljava/lang/String;ILjava/lang/String;)V",
                &[
                    JValue::Object(activity.as_obj()),
                    JValue::Object(&host_jstr),
                    JValue::Int(GRPC_PORT),
                    JValue::Object(&uid_jstr),
                ],
            )
            .map_err(|e| format!("{e:?}"))?;
        }
        None => {
            env.call_static_method(JClass::from(cls), method, "()V", &[])
                .map_err(|e| format!("{e:?}"))?;
        }
    }
    Ok(())
}

fn load_class<'a>(
    env: &mut JNIEnv<'a>,
    activity: &GlobalRef,
    class_name: &str,
) -> Result<JObject<'a>, String> {
    let class_loader = env
        .call_method(
            activity.as_obj(),
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )
        .map_err(|e| format!("{e:?}"))?
        .l()
        .map_err(|e| format!("{e:?}"))?;

    let name = env.new_string(class_name).map_err(|e| format!("{e:?}"))?;
    env.call_method(
        class_loader,
        "loadClass",
        "(Ljava/lang/String;)Ljava/lang/Class;",
        &[JValue::Object(&name)],
    )
    .map_err(|e| format!("{e:?}"))?
    .l()
    .map_err(|e| format!("{e:?}"))
}
