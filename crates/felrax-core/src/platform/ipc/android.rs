//! Android handling for IPC transport.

use crate::group::GroupProtocol;
use crate::notifications::{NotificationCenterHandle, NotificationEvent};
use crate::{
    camera::{
        android::{
            notify_network_change as notify_camera_network_change, set_camera_offer_payload,
            stream_groups,
        },
        iroh::notify_network_change as notify_viewer_network_change,
    },
    platform::try_get_platform_context,
    plugin::capability,
};
use crossbeam_channel::Receiver;
use jni::{
    EnvUnowned,
    objects::{JByteArray, JClass, JString},
    sys::{JNI_FALSE, JNI_TRUE, jboolean, jbyteArray, jdouble, jlong},
};
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

struct AndroidNotificationStream {
    center: NotificationCenterHandle,
    receiver: Receiver<NotificationEvent>,
    pending: VecDeque<NotificationEvent>,
}

static NOTIFICATION_STREAM: OnceLock<Mutex<Option<AndroidNotificationStream>>> = OnceLock::new();

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_notifyNetworkChanged(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) {
    notify_viewer_network_change();
    notify_camera_network_change();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_dispatchExternalLocation(
    _env: EnvUnowned<'_>,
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
    mut env: EnvUnowned<'_>,
    _class: JClass,
    plugin_id: JString,
) {
    crate::platform::jni::with_unowned_env(&mut env, |env| {
        let Ok(plugin_id) = plugin_id.try_to_string(env) else {
            return Ok(());
        };
        if let Some(context) = try_get_platform_context() {
            context.plugins.disconnect_plugin_sessions(&plugin_id);
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_isReady(
    _env: EnvUnowned<'_>,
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
    mut env: EnvUnowned<'_>,
    _class: JClass,
    plugin_id: JString,
) -> jboolean {
    crate::platform::jni::with_unowned_env(&mut env, |env| {
        let Ok(plugin_id) = plugin_id.try_to_string(env) else {
            return Ok(JNI_FALSE);
        };
        let Some(context) = try_get_platform_context() else {
            return Ok(JNI_FALSE);
        };
        context.plugins.register_trusted_web_plugin(
            plugin_id,
            capability::ALL.iter().map(|value| (*value).to_owned()),
        );
        Ok(JNI_TRUE)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_registerTrustedTransport(
    mut env: EnvUnowned<'_>,
    _class: JClass,
    plugin_id: JString,
) -> jboolean {
    crate::platform::jni::with_unowned_env(&mut env, |env| {
        let Ok(plugin_id) = plugin_id.try_to_string(env) else {
            return Ok(JNI_FALSE);
        };
        let Some(context) = try_get_platform_context() else {
            return Ok(JNI_FALSE);
        };
        context.plugins.register_plugin(
            plugin_id,
            [capability::NETWORK_TRANSPORT, capability::GROUPS_READ]
                .into_iter()
                .map(str::to_owned),
            None,
        );
        Ok(JNI_TRUE)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_pluginRequest(
    mut env: EnvUnowned<'_>,
    _class: JClass,
    _bus_handle: i64,
    bytes: JByteArray,
) -> jbyteArray {
    crate::platform::jni::with_unowned_env(&mut env, |env| {
        let input = match env.convert_byte_array(bytes) {
            Ok(input) => input,
            Err(_) => return Ok(std::ptr::null_mut()),
        };
        let Some(context) = try_get_platform_context() else {
            return Ok(std::ptr::null_mut());
        };
        let output = context.plugins.handle_json(&input);
        Ok(env
            .byte_array_from_slice(&output)
            .map(|array| array.into_raw())
            .unwrap_or(std::ptr::null_mut()))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_waitPluginEvent(
    mut env: EnvUnowned<'_>,
    _class: JClass,
    _bus_handle: i64,
    session_id: i64,
    timeout_millis: i64,
) -> jbyteArray {
    crate::platform::jni::with_unowned_env(&mut env, |env| {
        let Some(context) = try_get_platform_context() else {
            return Ok(std::ptr::null_mut());
        };
        let timeout = std::time::Duration::from_millis(timeout_millis.clamp(0, 30_000) as u64);
        let Some(output) = context.plugins.wait_json(session_id as u64, timeout) else {
            return Ok(std::ptr::null_mut());
        };
        Ok(env
            .byte_array_from_slice(&output)
            .map(|array| array.into_raw())
            .unwrap_or(std::ptr::null_mut()))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_runtime_FelraxNative_waitNotification(
    mut env: EnvUnowned<'_>,
    _class: JClass,
    timeout_millis: i64,
) -> jbyteArray {
    crate::platform::jni::with_unowned_env(&mut env, |env| {
        let timeout = Duration::from_millis(timeout_millis.clamp(0, 30_000) as u64);
        let deadline = Instant::now() + timeout;
        let context = loop {
            if let Some(context) = try_get_platform_context() {
                break context;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(std::ptr::null_mut());
            }
            std::thread::sleep(remaining.min(Duration::from_millis(25)));
        };
        let center = context.notifications.clone();
        let mut stream = NOTIFICATION_STREAM.get_or_init(|| Mutex::new(None)).lock();
        if stream
            .as_ref()
            .is_none_or(|current| !Arc::ptr_eq(&current.center, &center))
        {
            let (receiver, snapshot) = center.subscribe_with_history();
            log::info!(
                "Android notification listener attached; replaying {} recent events",
                snapshot.events.len()
            );
            *stream = Some(AndroidNotificationStream {
                center,
                receiver,
                pending: snapshot.events.into(),
            });
        }
        let Some(stream) = stream.as_mut() else {
            return Ok(std::ptr::null_mut());
        };
        let event = if let Some(event) = stream.pending.pop_front() {
            Some(event)
        } else {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                None
            } else {
                match stream.receiver.recv_timeout(remaining) {
                    Ok(event) => Some(event),
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => None,
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                        log::warn!("Android notification listener disconnected");
                        let center = context.notifications.clone();
                        let (receiver, snapshot) = center.subscribe_with_history();
                        let mut replacement = AndroidNotificationStream {
                            center,
                            receiver,
                            pending: snapshot.events.into(),
                        };
                        let event = replacement.pending.pop_front();
                        *stream = replacement;
                        event
                    }
                }
            }
        };
        let Some(event) = event else {
            return Ok(std::ptr::null_mut());
        };
        let output = serde_json::json!({
            "id": event.id,
            "kind": event.kind,
            "title": event.title,
            "body": event.body,
        })
        .to_string();
        Ok(env
            .byte_array_from_slice(output.as_bytes())
            .map(|array| array.into_raw())
            .unwrap_or(std::ptr::null_mut()))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraCapture_sendCameraSignal(
    mut env: EnvUnowned<'_>,
    _class: JClass,
    signal_type: i32,
    _from_uid: JString,
    to_uid: JString,
    payload: JString,
) {
    crate::platform::jni::with_unowned_env(&mut env, |env| {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let Some(ctx) = try_get_platform_context() else {
                return;
            };

            let to: String = to_uid.try_to_string(env).unwrap_or_default();
            let pay: String = payload.try_to_string(env).unwrap_or_default();

            use crate::{
                envelope::EnvelopeBuilder,
                felrax_message::{CameraMediaKind, CameraSignal, CameraSignalType},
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
            match sig_type {
                CameraSignalType::Offer => set_camera_offer_payload(Some(pay.clone())),
                CameraSignalType::Leave => set_camera_offer_payload(None),
                _ => {}
            }

            let srtp_offer = pay.starts_with("SRTP1:");
            let (identity, destinations) = {
                let profile = ctx.profile.read();
                let identity = profile.identity.clone();
                let destinations = stream_groups()
                    .into_iter()
                    .filter_map(|group_id| {
                        profile
                            .groups
                            .send_group(group_id)
                            .filter(|group| {
                                !srtp_offer || group.protocol == GroupProtocol::StaticGroupKey
                            })
                            .map(|group| (group.id, group.key_epoch, group.protocol))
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
                video_codec: crate::camera::VideoCodec::from_wire(
                    crate::camera::android::video_codec(),
                ) as i32,
                media_kind: CameraMediaKind::Video as i32,
            };

            let mut messages = Vec::with_capacity(destinations.len());
            for (group, epoch, protocol) in destinations {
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
                    summary: "action=send kind=camera-offer".to_owned(),
                    content,
                    sequence: 0,
                    policy: PublishPolicy {
                        coalesce_key: Some((
                            crate::group::encode_group_id(group).to_vec(),
                            format!("camera:{}:{}", signal.from_uid, signal.to_uid).into_bytes(),
                        )),
                        persist_state: true,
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
        Ok(())
    });
}
