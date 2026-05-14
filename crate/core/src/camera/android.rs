use jni::{
    JNIEnv,
    objects::{GlobalRef, JClass, JObject, JValue},
    sys::jint,
};

use super::{CameraFrame, push_frame};

pub const GRPC_HOST: &str = "212.227.39.208";
pub const GRPC_PORT: i32 = 50051;

/// Start camera streaming.
/// `mode`: "RTP_UDP" or "WEBRTC"
pub fn start_capture(stream_uid: &str, mode: &str) {
    if let Err(e) = call_capture("start", Some((stream_uid, mode))) {
        log::error!("camera start_capture: {e}");
    }
}

pub fn stop_capture(mode: &str) {
    if let Err(e) = call_capture("stop", Some((mode, ""))) {
        log::error!("camera stop_capture: {e}");
    }
}

/// Open the native RTP viewer Activity.
pub fn open_video_view(multicast_group: &str, rtp_port: i32) {
    let result = (|| -> Result<(), String> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{e:?}"))?;
        let mut env = vm.attach_current_thread().map_err(|e| format!("{e:?}"))?;
        let activity = unsafe { JObject::from_raw(ctx.context() as jni::sys::jobject) };
        let activity = env.new_global_ref(activity).map_err(|e| format!("{e:?}"))?;

        let cls = load_class(&mut env, &activity, "ee.felrax.android.CameraCapture")?;
        let group_jstr = env
            .new_string(multicast_group)
            .map_err(|e| format!("{e:?}"))?;

        env.call_static_method(
            JClass::from(cls),
            "openViewer",
            "(Landroid/content/Context;Ljava/lang/String;I)V",
            &[
                JValue::Object(activity.as_obj()),
                JValue::Object(&group_jstr),
                JValue::Int(rtp_port),
            ],
        )
        .map_err(|e| format!("{e:?}"))?;
        Ok(())
    })();
    if let Err(e) = result {
        log::error!("open_video_view: {e}");
    }
}

/// Open a WebRTC stream URL in the device browser.
pub fn open_webrtc_browser(url: &str) {
    let result = (|| -> Result<(), String> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{e:?}"))?;
        let mut env = vm.attach_current_thread().map_err(|e| format!("{e:?}"))?;
        let activity = unsafe { JObject::from_raw(ctx.context() as jni::sys::jobject) };
        let activity = env.new_global_ref(activity).map_err(|e| format!("{e:?}"))?;

        let cls = load_class(&mut env, &activity, "ee.felrax.android.CameraCapture")?;
        let url_jstr = env.new_string(url).map_err(|e| format!("{e:?}"))?;

        env.call_static_method(
            JClass::from(cls),
            "openWebRtcBrowser",
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &[JValue::Object(activity.as_obj()), JValue::Object(&url_jstr)],
        )
        .map_err(|e| format!("{e:?}"))?;
        Ok(())
    })();
    if let Err(e) = result {
        log::error!("open_webrtc_browser: {e}");
    }
}

fn call_capture(method: &str, args: Option<(&str, &str)>) -> Result<(), String> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{e:?}"))?;
    let mut env = vm.attach_current_thread().map_err(|e| format!("{e:?}"))?;
    let activity = unsafe { JObject::from_raw(ctx.context() as jni::sys::jobject) };
    let activity = env.new_global_ref(activity).map_err(|e| format!("{e:?}"))?;

    let cls = load_class(&mut env, &activity, "ee.felrax.android.CameraCapture")?;

    match args {
        Some((uid_or_mode, mode)) if method == "start" => {
            // start(context, mode, host, port, uid)
            let mode_jstr = env.new_string(mode).map_err(|e| format!("{e:?}"))?;
            let host_jstr = env.new_string(GRPC_HOST).map_err(|e| format!("{e:?}"))?;
            let uid_jstr = env.new_string(uid_or_mode).map_err(|e| format!("{e:?}"))?;
            env.call_static_method(
                JClass::from(cls),
                "start",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;)V",
                &[
                    JValue::Object(activity.as_obj()),
                    JValue::Object(&mode_jstr),
                    JValue::Object(&host_jstr),
                    JValue::Int(GRPC_PORT),
                    JValue::Object(&uid_jstr),
                ],
            ).map_err(|e| format!("{e:?}"))?;
        }
        Some((mode, _)) => {
            // stop(context, mode) — wait, stop takes mode as String in Kotlin
            // Actually Kotlin stop(mode: String) doesn't take context
            let mode_jstr = env.new_string(mode).map_err(|e| format!("{e:?}"))?;
            env.call_static_method(
                JClass::from(cls),
                "stop",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&mode_jstr)],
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
