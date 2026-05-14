use crate::plugin::HOST_BUS;
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass, JString, JValue},
    sys::jbyteArray,
};
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;

/// Deliver an incoming WebRtcSignal (ANSWER / ICE / LEAVE) to the Kotlin
/// CameraWebRtcSender via JNI so it can set the remote description / add
/// ICE candidates.  Called from apply_plugin_command on Android.
pub fn deliver_webrtc_signal_to_kotlin(signal_type: i32, from_uid: &str, payload: &str) {
    let result = (|| -> Result<(), String> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{e:?}"))?;
        let mut env = vm.attach_current_thread().map_err(|e| format!("{e:?}"))?;

        let activity =
            unsafe { jni::objects::JObject::from_raw(ctx.context() as jni::sys::jobject) };
        let activity_ref = env.new_global_ref(activity).map_err(|e| format!("{e:?}"))?;

        // Load CameraWebRtcSender via the app's class loader
        let class_loader = env
            .call_method(
                activity_ref.as_obj(),
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                &[],
            )
            .map_err(|e| format!("{e:?}"))?
            .l()
            .map_err(|e| format!("{e:?}"))?;
        let class_name = env
            .new_string("ee.felrax.android.CameraWebRtcSender")
            .map_err(|e| format!("{e:?}"))?;
        let cls = env
            .call_method(
                &class_loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&class_name)],
            )
            .map_err(|e| format!("{e:?}"))?
            .l()
            .map_err(|e| format!("{e:?}"))?;

        let from_jstr = env.new_string(from_uid).map_err(|e| format!("{e:?}"))?;
        let payload_jstr = env.new_string(payload).map_err(|e| format!("{e:?}"))?;

        env.call_static_method(
            jni::objects::JClass::from(cls),
            "deliverSignal",
            "(ILjava/lang/String;Ljava/lang/String;)V",
            &[
                JValue::Int(signal_type),
                JValue::Object(&from_jstr),
                JValue::Object(&payload_jstr),
            ],
        )
        .map_err(|e| format!("{e:?}"))?;

        // Also deliver to CameraWebRtcReceiver so it can answer offers
        let recv_name = env
            .new_string("ee.felrax.android.CameraWebRtcReceiver")
            .map_err(|e| format!("{e:?}"))?;
        let recv_cls = env
            .call_method(
                &class_loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&recv_name)],
            )
            .map_err(|e| format!("{e:?}"))?
            .l()
            .map_err(|e| format!("{e:?}"))?;
        let _ = env.call_static_method(
            jni::objects::JClass::from(recv_cls),
            "deliverSignal",
            "(ILjava/lang/String;Ljava/lang/String;)V",
            &[
                JValue::Int(signal_type),
                JValue::Object(&from_jstr),
                JValue::Object(&payload_jstr),
            ],
        );

        Ok(())
    })();
    if let Err(e) = result {
        log::warn!("deliver_webrtc_signal_to_kotlin: {e}");
    }
}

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

    // HOST_BUS may be None if the network plugin reconnects via Binder before
    // android_main has had a chance to call init_host_bus (e.g. after a crash
    // restart).  Return null rather than panicking — the plugin will retry.
    let Some(bus) = HOST_BUS.get() else {
        return std::ptr::null_mut();
    };

    let out = bus.submit_message(&in_bytes);

    match env.byte_array_from_slice(&out) {
        Ok(arr) => arr.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Called from Kotlin (CameraWebRtcSender / receiver) to broadcast a WebRtcSignal
/// through the host PluginBus without needing a bus handle.
/// signal_type: 0=OFFER  1=ANSWER  2=ICE_CANDIDATE  3=LEAVE
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraCapture_sendWebRtcSignal(
    mut env: JNIEnv,
    _class: JClass,
    signal_type: i32,
    from_uid: JString,
    to_uid: JString,
    payload: JString,
) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let Some(bus) = HOST_BUS.get() else {
            return;
        };

        let from: String = env
            .get_string(&from_uid)
            .map(|s| s.into())
            .unwrap_or_default();
        let to: String = env
            .get_string(&to_uid)
            .map(|s| s.into())
            .unwrap_or_default();
        let pay: String = env
            .get_string(&payload)
            .map(|s| s.into())
            .unwrap_or_default();

        use crate::felrax_message::{
            Command, Envelope, Version, WebRtcSignal, WebRtcSignalType, command, envelope,
        };
        use prost::Message;
        use prost_types::Timestamp;
        use std::time::{SystemTime, UNIX_EPOCH};

        let d = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let sig_type = match signal_type {
            0 => WebRtcSignalType::Offer,
            1 => WebRtcSignalType::Answer,
            2 => WebRtcSignalType::IceCandidate,
            _ => WebRtcSignalType::Leave,
        };

        let env_msg = Envelope {
            version: Version::Version1 as i32,
            uid: uuid::Uuid::new_v4().to_string(),
            ts: Some(Timestamp {
                seconds: d.as_secs() as i64,
                nanos: 0,
            }),
            sender_uid: from.clone(),
            group: 0,
            body: Some(envelope::Body::Command(Command {
                cmd: Some(command::Cmd::WebrtcSignal(WebRtcSignal {
                    from_uid: from,
                    to_uid: to,
                    r#type: sig_type as i32,
                    payload: pay,
                    ts_ms: d.as_millis() as i64,
                })),
            })),
        };

        bus.publish_event(env_msg);
    }));
    if result.is_err() {
        log::error!("sendWebRtcSignal panic");
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_PluginNative_pollEvent(
    env: JNIEnv,
    _class: JClass,
    _bus_handle: i64,
) -> jbyteArray {
    let res = catch_unwind(AssertUnwindSafe(|| {
        let Some(bus) = HOST_BUS.get() else {
            return std::ptr::null_mut();
        };
        let Some(out) = bus.try_poll_event_bytes() else {
            return std::ptr::null_mut();
        };
        match env.byte_array_from_slice(&out) {
            Ok(arr) => arr.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    }));

    res.unwrap_or(std::ptr::null_mut())
}
