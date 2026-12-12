//! Android handling for Felrax core camera.

use crate::platform::try_get_platform_context;
use crate::{
    camera::{VideoCodec, push_preview_nal},
    group::{GroupId, MemberStatus},
    platform::jni::{find_app_class, with_activity, with_env, with_unowned_env},
};
use std::sync::OnceLock;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

#[cfg(target_os = "android")]
use super::iroh::camera_endpoint;

#[cfg(target_os = "android")]
use super::{av1::SequenceHeader, vp8::Vp8Frame};

#[cfg(target_os = "android")]
use crate::platform::ipc::android::publish_camera_offer;

#[cfg(target_os = "android")]
use base64::Engine as _;

#[cfg(target_os = "android")]
use libsrtp::SendSession;

#[cfg(target_os = "android")]
use zeroize::Zeroize;

#[cfg(target_os = "android")]
use iroh::Watcher as _;

#[cfg(target_os = "android")]
use jni::{
    EnvUnowned,
    objects::{Global, JByteArray, JClass, JValue},
    sys::{JNI_FALSE, JNI_TRUE, jboolean, jbyteArray, jint},
};

static IROH_RT: std::sync::LazyLock<Option<tokio::runtime::Runtime>> =
    std::sync::LazyLock::new(|| tokio::runtime::Runtime::new().ok());

// this might change
#[cfg(target_os = "android")]
const MAX_CAMERA_VIEWERS: usize = 40;

#[cfg(target_os = "android")]
const CAMERA_VIEWER_QUEUE_CAPACITY: usize = 8;

#[cfg(target_os = "android")]
pub struct IrohSettings {
    pub fps: i32,
    pub bitrate: i32,
    pub width: i32,
    pub height: i32,
    pub front_camera: bool,
    pub iframe_interval: i32,
    pub video_codec: i32,
}

struct AndroidCameraState {
    stream_groups: Vec<GroupId>,
    generation: u64,
    settings: IrohSettings,
    sender: Option<SenderState>,
    last_offer_payload: Option<String>,
    max_fps: i32,
    decoder_class: Option<Arc<Global<JClass<'static>>>>,
}

static CAMERA_STATE: OnceLock<Mutex<AndroidCameraState>> = OnceLock::new();

#[cfg(target_os = "android")]
static RTP_SRTP_SENDER: OnceLock<Mutex<Option<SendSession>>> = OnceLock::new();

#[cfg(target_os = "android")]
fn rtp_srtp_sender() -> &'static Mutex<Option<SendSession>> {
    RTP_SRTP_SENDER.get_or_init(|| Mutex::new(None))
}

fn camera_state() -> &'static Mutex<AndroidCameraState> {
    CAMERA_STATE.get_or_init(|| {
        Mutex::new(AndroidCameraState {
            stream_groups: Vec::new(),
            generation: 0,
            settings: IrohSettings {
                fps: 15,
                bitrate: 1_500_000,
                width: 480,
                height: 360,
                front_camera: false,
                iframe_interval: 1,
                video_codec: VideoCodec::default_codec() as i32,
            },
            sender: None,
            last_offer_payload: None,
            max_fps: 30,
            decoder_class: None,
        })
    })
}

pub fn set_stream_groups(groups: &[GroupId]) {
    if let Ok(mut state) = camera_state().lock() {
        state.stream_groups.clear();
        state.stream_groups.extend_from_slice(groups);
    }
}

pub fn stream_groups() -> Vec<GroupId> {
    camera_state()
        .lock()
        .map(|state| state.stream_groups.clone())
        .unwrap_or_default()
}

pub fn video_codec() -> i32 {
    camera_state()
        .lock()
        .map(|state| state.settings.video_codec)
        .unwrap_or(0)
}

#[cfg(target_os = "android")]
pub(crate) fn current_camera_offer_payload() -> Option<String> {
    let state = camera_state().lock().ok()?;
    if let Some(sender) = state.sender.as_ref() {
        serde_json::to_vec(&sender.endpoint.addr())
            .ok()
            .map(|address| base64::engine::general_purpose::STANDARD.encode(address))
    } else {
        state
            .last_offer_payload
            .as_ref()
            .filter(|payload| payload.starts_with("SRTP1:"))
            .cloned()
    }
}

#[cfg(target_os = "android")]
pub(crate) fn set_camera_offer_payload(payload: Option<String>) {
    if let Ok(mut state) = camera_state().lock() {
        state.last_offer_payload = payload;
    }
}

#[cfg(target_os = "android")]
struct SenderState {
    endpoint: iroh::Endpoint,
    viewers: Vec<ViewerQueue>,
    next_viewer_id: u64,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    sent_count: u64,
    codec: VideoCodec,
    shutdown: Arc<AtomicBool>,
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
        let address = super::iroh::notify_endpoint_network_change(&endpoint).await;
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
struct ViewerQueue {
    id: u64,
    remote_id: [u8; 32],
    connection: iroh::endpoint::Connection,
    tx: crossbeam_channel::Sender<Vec<u8>>,
    rx: crossbeam_channel::Receiver<Vec<u8>>,
    waiting_for_keyframe: bool,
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
        let session = super::rtp::new_srtp_sender(&key, &salt, ssrc as u32);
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

#[cfg(target_os = "android")]
fn queue_viewer_nal(viewer: &ViewerQueue, nal: &[u8]) -> bool {
    viewer.tx.try_send(nal.to_vec()).is_ok()
}

#[cfg(target_os = "android")]
fn clear_viewer_queue(viewer: &ViewerQueue) {
    while viewer.rx.try_recv().is_ok() {}
}

#[cfg(target_os = "android")]
fn request_keyframe() {
    if let Err(error) = with_env(|env| {
        let class = find_app_class(env, "app.felrax.CameraSender")?;
        env.call_static_method(
            class,
            jni::jni_str!("requestKeyFrame"),
            jni::jni_sig!("()V"),
            &[],
        )
        .map_err(|error| format!("CameraSender.requestKeyFrame failed: {error:?}"))?;
        Ok(())
    }) {
        log::warn!("unable to request a camera keyframe: {error}");
    }
}

#[cfg(target_os = "android")]
pub(crate) fn request_preview_keyframe() {
    request_keyframe();
}

#[cfg(target_os = "android")]
async fn wait_for_shutdown(shutdown: &AtomicBool) {
    while !shutdown.load(Ordering::Acquire) {
        tokio::time::sleep(web_time::Duration::from_millis(100)).await;
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getTargetFps(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .fps
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getTargetBitrate(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .bitrate
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getTargetWidth(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .width
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getTargetHeight(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .height
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_isFrontCamera(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> bool {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .front_camera
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getIFrameInterval(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .iframe_interval
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_getVideoCodec(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .video_codec
}

#[cfg(target_os = "android")]
pub fn configure_camera(
    fps: i32,
    bitrate: i32,
    width: i32,
    height: i32,
    front: bool,
    iframe: i32,
    video_codec: i32,
) {
    let mut s = camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    s.settings.fps = fps;
    s.settings.bitrate = bitrate;
    s.settings.width = width;
    s.settings.height = height;
    s.settings.front_camera = front;
    s.settings.iframe_interval = iframe;
    s.settings.video_codec = video_codec;
    s.last_offer_payload = None;
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_felrax_CameraSender_setMaxFps(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    max_fps: i32,
) {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .max_fps = max_fps;
    log::info!("Camera max FPS reported: {max_fps}");
}

pub fn get_max_fps() -> i32 {
    #[cfg(target_os = "android")]
    {
        camera_state()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .max_fps
    }
    #[cfg(not(target_os = "android"))]
    {
        60
    }
}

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

#[cfg(target_os = "android")]
pub fn start_capture(stream_uid: &str, mode: &str) {
    let multicast_group = super::rtp::multicast_group_for(stream_uid);
    if let Err(e) = call_capture("start", Some((stream_uid, mode, &multicast_group))) {
        log::error!("camera start_capture: {e}");
    }
}

#[cfg(target_os = "android")]
pub fn stop_capture(mode: &str) {
    if let Err(e) = call_capture("stop", Some((mode, "", ""))) {
        log::error!("camera stop_capture: {e}");
    }
}

#[cfg(target_os = "android")]
fn call_capture(method: &str, args: Option<(&str, &str, &str)>) -> Result<(), String> {
    with_activity(|env, activity| {
        let class = find_app_class(env, "app.felrax.CameraCapture")?;
        match args {
            Some((uid_or_mode, mode, multicast_group)) if method == "start" => {
                let mode_jstr = env.new_string(mode).map_err(|e| format!("{e:?}"))?;
                let multicast_jstr = env
                    .new_string(multicast_group)
                    .map_err(|e| format!("{e:?}"))?;
                let uid_jstr = env.new_string(uid_or_mode).map_err(|e| format!("{e:?}"))?;
                env.call_static_method(
                        class,
                        jni::jni_str!("start"),
                        jni::jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;)V"),
                        &[
                            JValue::Object(&activity),
                            JValue::Object(&mode_jstr),
                            JValue::Object(&multicast_jstr),
                            JValue::Int(5004),
                            JValue::Object(&uid_jstr),
                        ],
                    ).map_err(|e| format!("CameraCapture.start failed: {e:?}"))?;
            }
            Some((_mode, _, _)) => {
                env.call_static_method(class, jni::jni_str!("stop"), jni::jni_sig!("()V"), &[])
                    .map_err(|e| format!("CameraCapture.stop failed: {e:?}"))?;
            }
            None => {
                let method_name = match method {
                    "start" => jni::jni_str!("start"),
                    "stop" => jni::jni_str!("stop"),
                    _ => return Err(format!("Unknown CameraCapture method: {method}")),
                };
                env.call_static_method(class, method_name, jni::jni_sig!("()V"), &[])
                    .map_err(|e| format!("CameraCapture.{method} failed: {e:?}"))?;
            }
        }
        Ok(())
    })
}
