use super::super::{av1::SequenceHeader, iroh::camera_endpoint, rtp, vp8::Vp8Frame};
use super::viewer_queue::{
    clear_viewer_queue, queue_viewer_nal, request_keyframe, wait_for_shutdown,
};
use super::{
    CAMERA_VIEWER_QUEUE_CAPACITY, IROH_RT, MAX_CAMERA_VIEWERS, ViewerQueue, camera_state,
    rtp_srtp_sender,
};
use crate::{
    camera::VideoCodec,
    group::MemberStatus,
    platform::jni::with_unowned_env,
    platform::{ipc::android::publish_camera_offer, try_get_platform_context},
};
use base64::Engine as _;
use iroh::Watcher as _;
use jni::{
    EnvUnowned,
    objects::{JByteArray, JClass},
    sys::{JNI_FALSE, JNI_TRUE, jboolean, jbyteArray, jint},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroize;
#[cfg(target_os = "android")]
pub(super) struct SenderState {
    pub(super) endpoint: iroh::Endpoint,
    viewers: Vec<ViewerQueue>,
    next_viewer_id: u64,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    sent_count: u64,
    codec: VideoCodec,
    pub(super) shutdown: Arc<AtomicBool>,
}

#[cfg(target_os = "android")]
pub(crate) fn notify_network_change() {
    let endpoint = camera_state()
        .lock()
        .ok()
        .and_then(|state| state.sender.as_ref().map(|sender| sender.endpoint.clone()));
    let Some(endpoint) = endpoint else {
        return;
    };
    let Some(runtime) = IROH_RT.as_ref() else {
        return;
    };

    runtime.handle().spawn(async move {
        let address = super::super::iroh::notify_endpoint_network_change(&endpoint).await;
        let is_current_sender = camera_state().lock().is_ok_and(|state| {
            state.sender.as_ref().is_some_and(|sender| {
                sender.endpoint.id() == endpoint.id() && !sender.shutdown.load(Ordering::Acquire)
            })
        });
        if !is_current_sender {
            return;
        }
        let Ok(address) = serde_json::to_vec(&address) else {
            log::warn!("Unable to serialize refreshed Android Iroh camera address");
            return;
        };
        let payload = base64::engine::general_purpose::STANDARD.encode(address);
        log::info!("Android Iroh camera network changed; publishing refreshed offer");
        publish_camera_offer(payload);
    });
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_startNode(
    mut env: EnvUnowned<'_>,
    _class: JClass,
) -> jbyteArray {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(context) = try_get_platform_context() else {
            return Err("Felrax platform context is unavailable".to_owned());
        };
        let identity = context.profile.read().identity.clone();
        let ep = camera_endpoint(&identity).map_err(|error| error.to_string())?;
        let Some(rt) = IROH_RT.as_ref() else {
            return Err("unable to initialize camera async runtime".to_owned());
        };
        let addr_json = rt.block_on(async {
            let addr = tokio::time::timeout(web_time::Duration::from_secs(8), async {
                let mut watcher = ep.watch_addr();
                loop {
                    let a = watcher.get();
                    let relay = a.relay_urls().next().map(|url| url.to_string());
                    if let Some(relay) = relay {
                        log::info!("iroh sender: relay ready {relay}");
                        return a;
                    }
                    match watcher.updated().await {
                        Ok(_) => {}
                        Err(_) => return a,
                    }
                }
            })
            .await
            .unwrap_or_else(|_| {
                log::warn!("iroh sender: timeout waiting for relay");
                ep.addr()
            });
            let addr_json = serde_json::to_vec(&addr).map_err(|e| format!("json: {e}"))?;

            if let Ok(guard) = camera_state().lock()
                && let Some(ref s) = guard.sender {
                    s.shutdown.store(true, Ordering::SeqCst);
                }

            let session_gen = {
                let mut state = camera_state()
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state.generation = state.generation.saturating_add(1);
                state.generation
            };
            let shutdown = Arc::new(AtomicBool::new(false));
            {
                let mut guard = camera_state()
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let codec = VideoCodec::from_wire(guard.settings.video_codec);
                guard.sender = Some(SenderState {
                    endpoint: ep.clone(),
                    viewers: Vec::new(),
                    next_viewer_id: 0,
                    sps: None,
                    pps: None,
                    sent_count: 0,
                    codec,
                    shutdown: shutdown.clone(),
                });
                guard.last_offer_payload = None;
            }

            let shut = shutdown.clone();
            let current_gen = session_gen;
            tokio::spawn(async move {
                log::info!("iroh sender: accept loop started (gen={current_gen})");
                let mut address_updates = ep.watch_addr();
                let mut published_address = address_updates.get();
                log::info!(
                    "iroh sender: publishing endpoint address relay_count={} direct_count={}",
                    published_address.relay_urls().count(),
                    published_address.ip_addrs().count()
                );
                if let Ok(address) = serde_json::to_vec(&published_address) {
                    publish_camera_offer(
                        base64::engine::general_purpose::STANDARD.encode(address),
                    );
                }
                let mut authorization_refresh =
                    tokio::time::interval(web_time::Duration::from_secs(1));
                loop {
                    if shut.load(Ordering::Relaxed)
                        || camera_state()
                            .lock()
                            .map(|state| state.generation != current_gen)
                            .unwrap_or(true)
                    {
                        log::info!("iroh sender: shutting down accept loop (gen={current_gen})");
                        break;
                    }
                    let incoming = match tokio::select! {
                        _ = wait_for_shutdown(&shut) => break,
                        _ = authorization_refresh.tick() => {
                            close_unauthorized_viewers();
                            continue;
                        },
                        updated = address_updates.updated() => {
                            match updated {
                                Ok(address) if address != published_address => {
                                    published_address = address.clone();
                                    log::info!(
                                        "iroh sender: endpoint address changed relay_count={} direct_count={}",
                                        address.relay_urls().count(),
                                        address.ip_addrs().count()
                                    );
                                    if let Ok(address) = serde_json::to_vec(&address) {
                                        publish_camera_offer(
                                            base64::engine::general_purpose::STANDARD.encode(address),
                                        );
                                    }
                                }
                                Ok(_) => {}
                                Err(error) => {
                                    log::warn!("iroh sender: endpoint address watcher stopped: {error}");
                                    break;
                                }
                            }
                            continue;
                        },
                        incoming = ep.accept() => incoming,
                    } {
                        Some(inc) => {
                            log::info!("iroh sender: got incoming");
                            inc
                        }
                        None => {
                            tokio::time::sleep(web_time::Duration::from_millis(200)).await;
                            continue;
                        }
                    };
                    let conn = match incoming.await {
                        Ok(c) => c,
                        Err(e) => {
                            log::warn!("iroh sender: incoming failed: {e}");
                            continue;
                        }
                    };
                    log::info!(
                        "iroh sender: viewer connected, remote={}",
                        conn.remote_id().fmt_short()
                    );
                    let remote_id = *conn.remote_id().as_bytes();
                    if !is_authorized_camera_viewer(&remote_id) {
                        log::warn!(
                            "iroh sender: rejected viewer not in a selected Felrax group remote={}",
                            conn.remote_id().fmt_short()
                        );
                        conn.close(0u32.into(), b"not an active member of a selected Felrax group");
                        continue;
                    }
                    let can_accept_viewer = camera_state()
                        .lock()
                        .ok()
                        .and_then(|state| {
                            state
                                .sender
                                .as_ref()
                                .map(|sender| sender.viewers.len() < MAX_CAMERA_VIEWERS)
                        })
                        .unwrap_or(false);
                    if !can_accept_viewer {
                        log::warn!("iroh sender: viewer limit reached");
                        continue;
                    }
                    let (mut send, _recv) = match tokio::select! {
                        _ = wait_for_shutdown(&shut) => break,
                        result = conn.open_bi() => result,
                    } {
                        Ok(s) => s,
                        Err(e) => {
                            log::warn!("iroh sender: open_bi failed: {e}");
                            continue;
                        }
                    };
                    let (nal_tx, nal_rx) =
                        crossbeam_channel::bounded::<Vec<u8>>(CAMERA_VIEWER_QUEUE_CAPACITY);
                    let viewer_id = {
                        let mut guard = camera_state()
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        let Some(sender) = guard.sender.as_mut() else {
                            break;
                        };
                        if sender.viewers.len() >= MAX_CAMERA_VIEWERS {
                            continue;
                        }
                        let viewer_id = sender.next_viewer_id;
                        sender.next_viewer_id = sender.next_viewer_id.wrapping_add(1);
                        sender.viewers.push(ViewerQueue {
                            id: viewer_id,
                            remote_id,
                            connection: conn.clone(),
                            tx: nal_tx.clone(),
                            rx: nal_rx.clone(),
                            waiting_for_keyframe: true,
                        });
                        viewer_id
                    };
                    log::info!("iroh sender: stream opened for viewer");
                    request_keyframe();
                    let s = shut.clone();
                    let flush_gen = current_gen;
                    tokio::spawn(async move {
                        loop {
                            if s.load(Ordering::Acquire) {
                                break;
                            }
                            match nal_rx.try_recv() {
                                Ok(nal) => {
                                    let len = (nal.len() as u32).to_be_bytes();
                                    let mut p = Vec::with_capacity(4 + nal.len());
                                    p.extend_from_slice(&len);
                                    p.extend_from_slice(&nal);
                                    let write = tokio::select! {
                                        _ = wait_for_shutdown(&s) => break,
                                        result = send.write_all(&p) => result,
                                    };
                                    if write.is_err() {
                                        break;
                                    }
                                }
                                Err(crossbeam_channel::TryRecvError::Empty) => {
                                    tokio::time::sleep(web_time::Duration::from_millis(3)).await;
                                }
                                Err(crossbeam_channel::TryRecvError::Disconnected) => break,
                            }
                            if camera_state()
                                .lock()
                                .map(|state| state.generation != flush_gen)
                                .unwrap_or(true)
                            {
                                break;
                            }
                        }
                        if let Ok(mut state) = camera_state().lock()
                            && state.generation == flush_gen
                            && let Some(sender) = state.sender.as_mut()
                        {
                            sender.viewers.retain(|viewer| viewer.id != viewer_id);
                        }
                        log::info!("iroh sender: viewer disconnected");
                    });
                }
                log::info!("iroh sender: accept loop ended (gen={current_gen})");
            });

            Ok::<_, String>(addr_json)
        })?;
        Ok::<_, String>(addr_json)
    }));
    match result {
        Ok(Ok(bytes)) => with_unowned_env(&mut env, |env| {
            env.byte_array_from_slice(&bytes)
                .map(|array| array.into_raw())
        }),
        Ok(Err(e)) => {
            log::error!("iroh start: {e}");
            std::ptr::null_mut()
        }
        Err(_) => {
            log::error!("iroh start panic");
            std::ptr::null_mut()
        }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_currentNodeAddress(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> jbyteArray {
    let address = camera_state()
        .lock()
        .ok()
        .and_then(|state| state.sender.as_ref().map(|sender| sender.endpoint.addr()))
        .and_then(|address| serde_json::to_vec(&address).ok());
    let Some(address) = address else {
        return std::ptr::null_mut();
    };
    with_unowned_env(&mut env, |env| {
        env.byte_array_from_slice(&address)
            .map(|array| array.into_raw())
    })
}

#[cfg(target_os = "android")]
fn selected_group_member_ids() -> Vec<[u8; 32]> {
    let groups = camera_state()
        .lock()
        .map(|state| state.stream_groups.clone())
        .unwrap_or_default();
    let Some(context) = try_get_platform_context() else {
        return Vec::new();
    };
    let profile = context.profile.read();
    let mut members = Vec::new();
    for group_id in groups {
        if let Some(group) = profile.groups.send_group(group_id) {
            members.extend(
                group
                    .members
                    .values()
                    .filter(|member| member.status == MemberStatus::Active)
                    .map(|member| member.signing_public_key),
            );
        }
    }
    members.sort_unstable();
    members.dedup();
    members
}

#[cfg(target_os = "android")]
fn is_authorized_camera_viewer(remote_id: &[u8; 32]) -> bool {
    selected_group_member_ids().contains(remote_id)
}

#[cfg(target_os = "android")]
fn close_unauthorized_viewers() {
    let allowed = selected_group_member_ids();
    if let Ok(mut state) = camera_state().lock()
        && let Some(sender) = state.sender.as_mut()
    {
        sender.viewers.retain(|viewer| {
            if allowed.contains(&viewer.remote_id) {
                true
            } else {
                viewer
                    .connection
                    .close(0u32.into(), b"Felrax group access revoked");
                false
            }
        });
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_stopNode(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) {
    if let Ok(mut guard) = camera_state().lock() {
        guard.generation = guard.generation.saturating_add(1);
        if let Some(ref s) = guard.sender {
            s.shutdown.store(true, Ordering::SeqCst);
            for viewer in &s.viewers {
                viewer
                    .connection
                    .close(0u32.into(), b"camera stream stopped");
            }
        }
        guard.sender = None;
        guard.last_offer_payload = None;
    }
    log::info!("iroh sender: stopNode done");
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_sendNalNative(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    bytes: JByteArray,
) {
    let nal = with_unowned_env(&mut env, |env| env.convert_byte_array(&bytes));
    if nal.is_empty() || nal.len() > 1024 * 1024 {
        return;
    }
    let mut request_sync_frame = false;
    if let Ok(mut guard) = camera_state().lock()
        && let Some(ref mut s) = guard.sender
    {
        let count = s.sent_count;
        if count == 0 || count % 100 == 0 {
            log::info!("iroh sender: queue NAL #{count} ({} bytes)", nal.len());
        }
        if s.codec.is_av1() {
            if let Some(sequence_header) = SequenceHeader::find(&nal) {
                s.sps = Some(sequence_header.as_temporal_unit());
            }
            let config = s.sps.clone();
            s.viewers.retain_mut(|viewer| {
                if viewer.waiting_for_keyframe {
                    clear_viewer_queue(viewer);
                    let queued = config
                        .as_deref()
                        .is_none_or(|header| queue_viewer_nal(viewer, header))
                        && queue_viewer_nal(viewer, &nal);
                    viewer.waiting_for_keyframe = !queued;
                    if !queued {
                        clear_viewer_queue(viewer);
                    }
                    return true;
                }
                if queue_viewer_nal(viewer, &nal) {
                    true
                } else {
                    clear_viewer_queue(viewer);
                    viewer.waiting_for_keyframe = true;
                    request_sync_frame = true;
                    true
                }
            });
        } else if s.codec.is_vp8() {
            let keyframe = Vp8Frame::new(&nal).is_keyframe();
            s.viewers.retain_mut(|viewer| {
                if viewer.waiting_for_keyframe {
                    if !keyframe {
                        return true;
                    }
                    clear_viewer_queue(viewer);
                    let queued = queue_viewer_nal(viewer, &nal);
                    viewer.waiting_for_keyframe = !queued;
                    if !queued {
                        clear_viewer_queue(viewer);
                    }
                    return true;
                }

                if queue_viewer_nal(viewer, &nal) {
                    true
                } else {
                    clear_viewer_queue(viewer);
                    viewer.waiting_for_keyframe = true;
                    request_sync_frame = true;
                    true
                }
            });
        } else {
            let kind = nal[0] & 0x1f;
            match kind {
                7 => s.sps = Some(nal.clone()),
                8 => s.pps = Some(nal.clone()),
                _ => {}
            }
            let sps = s.sps.clone();
            let pps = s.pps.clone();
            s.viewers.retain_mut(|viewer| {
                if viewer.waiting_for_keyframe {
                    if kind != 5 {
                        return true;
                    }
                    clear_viewer_queue(viewer);
                    let queued = sps
                        .as_deref()
                        .is_none_or(|unit| queue_viewer_nal(viewer, unit))
                        && pps
                            .as_deref()
                            .is_none_or(|unit| queue_viewer_nal(viewer, unit))
                        && queue_viewer_nal(viewer, &nal);
                    viewer.waiting_for_keyframe = !queued;
                    if !queued {
                        clear_viewer_queue(viewer);
                    }
                    return true;
                }

                if queue_viewer_nal(viewer, &nal) {
                    true
                } else {
                    clear_viewer_queue(viewer);
                    viewer.waiting_for_keyframe = true;
                    request_sync_frame = true;
                    true
                }
            });
        }
        s.sent_count = count + 1;
    }
    if request_sync_frame {
        request_keyframe();
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_configureRtpSrtp(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    key: JByteArray<'_>,
    salt: JByteArray<'_>,
    ssrc: jint,
) -> jboolean {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut key = with_unowned_env(&mut env, |env| env.convert_byte_array(&key));
        let mut salt = with_unowned_env(&mut env, |env| env.convert_byte_array(&salt));
        if key.len() != 16 || salt.len() != 12 {
            key.zeroize();
            salt.zeroize();
            log::warn!("invalid SRTP AES-128-GCM key material");
            return false;
        }
        let session = rtp::new_srtp_sender(&key, &salt, ssrc as u32);
        key.zeroize();
        salt.zeroize();
        let session = match session {
            Ok(session) => session,
            Err(error) => {
                log::error!("unable to configure RTP encryption: {error}");
                return false;
            }
        };
        if let Ok(mut sender) = rtp_srtp_sender().lock() {
            *sender = Some(session);
            true
        } else {
            false
        }
    }));
    match result {
        Ok(true) => JNI_TRUE,
        _ => JNI_FALSE,
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_protectRtpPacket(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    packet: JByteArray<'_>,
) -> jbyteArray {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let packet = with_unowned_env(&mut env, |env| env.convert_byte_array(&packet));
        let Ok(mut sender) = rtp_srtp_sender().lock() else {
            return std::ptr::null_mut();
        };
        let Some(sender) = sender.as_mut() else {
            return std::ptr::null_mut();
        };
        let protected = match sender.rtp_protect(packet) {
            Ok(packet) => packet,
            Err(error) => {
                log::warn!("unable to protect RTP packet: {error}");
                return std::ptr::null_mut();
            }
        };
        with_unowned_env(&mut env, |env| {
            env.byte_array_from_slice(&protected)
                .map(|array| array.into_raw())
        })
    }));
    result.unwrap_or(std::ptr::null_mut())
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_clearRtpSrtp(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) {
    if let Ok(mut sender) = rtp_srtp_sender().lock() {
        *sender = None;
    }
}
