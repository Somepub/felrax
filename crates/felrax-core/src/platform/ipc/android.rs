use crate::group::GroupProtocol;
use crate::notifications::NotificationEvent;
use crate::{
    camera::android::stream_groups, platform::try_get_platform_context, plugin::capability,
};
use crossbeam_channel::Receiver;
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass, JString},
    sys::{JNI_FALSE, JNI_TRUE, jboolean, jbyteArray, jdouble, jlong},
};
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::sync::OnceLock;

static NOTIFICATION_RX: OnceLock<Receiver<NotificationEvent>> = OnceLock::new();

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_dispatchExternalLocation(
    _env: JNIEnv,
    _class: JClass,
    latitude: jdouble,
    longitude: jdouble,
    altitude: jdouble,
    speed: jdouble,
    heading_deg: jdouble,
    timestamp: jlong,
) -> jboolean {
    let Some(context) = try_get_platform_context() else {
        return JNI_FALSE;
    };
    let Some(gps) = context.gps.as_ref() else {
        return JNI_FALSE;
    };
    let timestamp = if timestamp > 0 {
        timestamp as u64
    } else {
        web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    };
    let option = |value: f64| value.is_finite().then_some(value);
    if gps.dispatch_external_location(
        latitude,
        longitude,
        option(altitude),
        option(speed),
        option(heading_deg).filter(|value| (0.0..360.0).contains(value)),
        timestamp,
    ) {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_pluginDisconnected(
    mut env: JNIEnv,
    _class: JClass,
    plugin_id: JString,
) {
    let Ok(plugin_id) = env.get_string(&plugin_id) else {
        return;
    };
    if let Some(context) = try_get_platform_context() {
        context
            .plugins
            .disconnect_plugin_sessions(&plugin_id.to_string_lossy());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_isReady(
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
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_registerTrustedWebUi(
    mut env: JNIEnv,
    _class: JClass,
    plugin_id: JString,
) -> jboolean {
    let Ok(plugin_id) = env.get_string(&plugin_id) else {
        return JNI_FALSE;
    };
    let Some(context) = try_get_platform_context() else {
        return JNI_FALSE;
    };
    context.plugins.register_trusted_web_plugin(
        plugin_id.to_string_lossy(),
        capability::ALL.iter().map(|value| (*value).to_owned()),
    );
    JNI_TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_registerTrustedTransport(
    mut env: JNIEnv,
    _class: JClass,
    plugin_id: JString,
) -> jboolean {
    let Ok(plugin_id) = env.get_string(&plugin_id) else {
        return JNI_FALSE;
    };
    let Some(context) = try_get_platform_context() else {
        return JNI_FALSE;
    };
    context.plugins.register_plugin(
        plugin_id.to_string_lossy(),
        [capability::NETWORK_TRANSPORT, capability::GROUPS_READ]
            .into_iter()
            .map(str::to_owned),
        None,
    );
    JNI_TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_pluginRequest(
    env: JNIEnv,
    _class: JClass,
    _bus_handle: i64,
    bytes: JByteArray,
) -> jbyteArray {
    let input = match env.convert_byte_array(bytes) {
        Ok(input) => input,
        Err(_) => return std::ptr::null_mut(),
    };
    let Some(context) = try_get_platform_context() else {
        return std::ptr::null_mut();
    };
    let output = context.plugins.handle_json(&input);
    env.byte_array_from_slice(&output)
        .map(|array| array.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_waitPluginEvent(
    env: JNIEnv,
    _class: JClass,
    _bus_handle: i64,
    session_id: i64,
    timeout_millis: i64,
) -> jbyteArray {
    let Some(context) = try_get_platform_context() else {
        return std::ptr::null_mut();
    };
    let timeout = std::time::Duration::from_millis(timeout_millis.clamp(0, 30_000) as u64);
    let Some(output) = context.plugins.wait_json(session_id as u64, timeout) else {
        return std::ptr::null_mut();
    };
    env.byte_array_from_slice(&output)
        .map(|array| array.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_waitNotification(
    env: JNIEnv,
    _class: JClass,
    timeout_millis: i64,
) -> jbyteArray {
    let Some(context) = try_get_platform_context() else {
        return std::ptr::null_mut();
    };
    let receiver = NOTIFICATION_RX.get_or_init(|| context.notifications.subscribe());
    let timeout = std::time::Duration::from_millis(timeout_millis.clamp(0, 30_000) as u64);
    let Ok(event) = receiver.recv_timeout(timeout) else {
        return std::ptr::null_mut();
    };
    let output = serde_json::json!({
        "id": event.id,
        "kind": event.kind,
        "title": event.title,
        "body": event.body,
    })
    .to_string();
    env.byte_array_from_slice(output.as_bytes())
        .map(|array| array.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraCapture_sendCameraSignal(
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
            envelope::EnvelopeBuilder,
            felrax_message::{CameraSignal, CameraSignalType},
            network::{bus::PublishPolicy, protocol_worker::OutboundGroupMessage},
        };
        use web_time::{SystemTime, UNIX_EPOCH};

        let d = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let sig_type = match signal_type {
            0 => CameraSignalType::Offer,
            1 => CameraSignalType::Answer,
            2 => CameraSignalType::IceCandidate,
            _ => CameraSignalType::Leave,
        };

        let (identity, destinations) = {
            let profile = ctx.profile.read();
            let identity = profile.identity.clone();
            let destinations = stream_groups()
                .into_iter()
                .filter_map(|group_id| {
                    profile
                        .groups
                        .send_group(group_id)
                        .map(|group| (group.id, group.key_epoch))
                })
                .collect::<Vec<_>>();
            (identity, destinations)
        };
        let signal = CameraSignal {
            from_uid: identity.uid.clone(),
            to_uid: to,
            r#type: sig_type as i32,
            payload: pay,
            ts_ms: d.as_millis() as i64,
        };

        let mut messages = Vec::with_capacity(destinations.len());
        for (group, epoch) in destinations {
            let protocol = ctx
                .profile
                .read()
                .groups
                .entries
                .values()
                .find(|candidate| candidate.id == group)
                .map(|candidate| candidate.protocol)
                .unwrap_or(GroupProtocol::StaticGroupKey);
            let content =
                EnvelopeBuilder::camera_signal_command(&identity, group, 0, signal.clone());
            messages.push(OutboundGroupMessage {
                group_id: group,
                group_name: ctx
                    .profile
                    .read()
                    .groups
                    .name_for_id(group)
                    .map(str::to_owned)
                    .unwrap_or_else(|| group.to_string()),
                protocol,
                epoch,
                summary: "action=send kind=iroh-offer".to_owned(),
                content,
                sequence: 0,
                policy: PublishPolicy {
                    coalesce_key: Some((
                        crate::group::encode_group_id(group).to_vec(),
                        format!("camera:{}:{}", signal.from_uid, signal.to_uid).into_bytes(),
                    )),
                    persist_state: false,
                    retain_state_history: false,
                    expires_at: signal.ts_ms.max(0) as u64 / 1000 + 60,
                    state_tombstone: false,
                },
                publication: None,
                object_id: None,
                is_pli: false,
            });
        }
        if !ctx.protocol_worker.submit_group_messages(messages) {
            log::error!("Failed to queue camera offer group-protocol batch");
        }
    }));

    if result.is_err() {
        log::error!("sendCameraSignal panic");
    }
}
