use crate::platform::try_get_platform_context;
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass, JString, JValue},
    sys::{JNI_FALSE, JNI_TRUE, jboolean, jbyteArray},
};
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;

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

    let Some(ctx) = try_get_platform_context() else {
        log::warn!("PluginNative_sendMessage called before platform initialization");
        return std::ptr::null_mut();
    };

    let bus = &ctx.network;
    let out = bus.receive_bytes(&in_bytes);

    match env.byte_array_from_slice(&out) {
        Ok(arr) => arr.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_PluginNative_isReady(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    if try_get_platform_context().is_some() {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraCapture_sendWebRtcSignal(
    mut env: JNIEnv,
    _class: JClass,
    signal_type: i32,
    _from_uid: JString,
    to_uid: JString,
    payload: JString,
) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let Some(ctx) = try_get_platform_context() else {
            return;
        };

        let to: String = env
            .get_string(&to_uid)
            .map(|s| s.into())
            .unwrap_or_default();
        let pay: String = env
            .get_string(&payload)
            .map(|s| s.into())
            .unwrap_or_default();

        use crate::{
            envelope::{EnvelopeBuilder, encrypt_group_envelope},
            felrax_message::{Version, WebRtcSignal, WebRtcSignalType},
        };
        use std::time::{SystemTime, UNIX_EPOCH};
        use zeroize::Zeroizing;

        let d = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let sig_type = match signal_type {
            0 => WebRtcSignalType::Offer,
            1 => WebRtcSignalType::Answer,
            2 => WebRtcSignalType::IceCandidate,
            _ => WebRtcSignalType::Leave,
        };

        let (identity, destinations) = {
            let profile = ctx.profile.read();
            let identity = profile.identity.clone();
            let destinations = crate::camera::android::stream_groups()
                .into_iter()
                .filter_map(|group_id| {
                    profile
                        .groups
                        .send_group(group_id)
                        .map(|group| (group.id, Zeroizing::new(group.passphrase.clone())))
                })
                .collect::<Vec<_>>();
            (identity, destinations)
        };
        let signal = WebRtcSignal {
            from_uid: identity.uid.clone(),
            to_uid: to,
            r#type: sig_type as i32,
            payload: pay,
            ts_ms: d.as_millis() as i64,
        };

        for (group, passphrase) in destinations {
            let sequence = ctx.profile_store.next_sequence();
            let content =
                EnvelopeBuilder::webrtc_signal_command(&identity, group, sequence, signal.clone());
            match encrypt_group_envelope(content, Version::Version1.into(), group, &passphrase) {
                Ok(envelope) => ctx.network.send_envelope(envelope),
                Err(error) => {
                    log::error!("Failed to encrypt WebRTC signal for group {group}: {error}");
                }
            }
        }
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
        let Some(ctx) = try_get_platform_context() else {
            return std::ptr::null_mut();
        };

        let Some(out) = ctx.network.try_recv_outbound_bytes() else {
            return std::ptr::null_mut();
        };

        match env.byte_array_from_slice(&out) {
            Ok(arr) => arr.into_raw(),

            Err(err) => {
                log::error!("Failed to create Java byte array: {:?}", err);
                std::ptr::null_mut()
            }
        }
    }));

    match res {
        Ok(arr) => arr,

        Err(_) => {
            log::error!("PluginNative_pollEvent panic");
            std::ptr::null_mut()
        }
    }
}
