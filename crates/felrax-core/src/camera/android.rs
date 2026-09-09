use crate::{
    camera::push_preview_nal,
    group::GroupId,
    platform::jni::{find_app_class, with_activity},
};
use std::sync::OnceLock;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

#[cfg(target_os = "android")]
use iroh::Watcher as _;
#[cfg(target_os = "android")]
use jni::{
    objects::{JByteArray, JClass, JValue},
    sys::jbyteArray,
    JNIEnv,
};

static IROH_RT: std::sync::LazyLock<Option<tokio::runtime::Runtime>> =
    std::sync::LazyLock::new(|| tokio::runtime::Runtime::new().ok());

#[cfg(target_os = "android")]
pub struct IrohSettings {
    pub fps: i32,
    pub bitrate: i32,
    pub width: i32,
    pub height: i32,
    pub front_camera: bool,
    pub iframe_interval: i32,
}

struct AndroidCameraState {
    stream_groups: Vec<GroupId>,
    generation: u64,
    settings: IrohSettings,
    sender: Option<SenderState>,
    max_fps: i32,
    decoder_class: Option<jni::objects::GlobalRef>,
}

static CAMERA_STATE: OnceLock<Mutex<AndroidCameraState>> = OnceLock::new();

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
            },
            sender: None,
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

#[cfg(target_os = "android")]
struct SenderState {
    nal_txs: Vec<crossbeam_channel::Sender<Vec<u8>>>,
    buffer: Vec<Vec<u8>>,
    sent_count: u64,
    shutdown: Arc<AtomicBool>,
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_startNode(
    env: JNIEnv,
    _class: JClass,
) -> jbyteArray {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(rt) = IROH_RT.as_ref() else {
            return Err("unable to initialize camera async runtime".to_owned());
        };
        let addr_json = rt.block_on(async {
            let ep = tokio::time::timeout(web_time::Duration::from_secs(15), async {
                iroh::endpoint::Endpoint::builder(iroh::endpoint::presets::N0)
                    .clear_address_lookup()
                    .alpns(vec![b"felrax-video".to_vec()])
                    .bind()
                    .await
            })
            .await
            .map_err(|_| "bind timed out (15s)".to_string())?
            .map_err(|e| format!("bind: {e}"))?;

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

            if let Ok(guard) = camera_state().lock() {
                if let Some(ref s) = guard.sender {
                    s.shutdown.store(true, Ordering::SeqCst);
                }
            }

            std::thread::sleep(web_time::Duration::from_millis(100));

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
                guard.sender = Some(SenderState {
                    nal_txs: Vec::new(),
                    buffer: Vec::new(),
                    sent_count: 0,
                    shutdown: shutdown.clone(),
                });
            }

            let shut = shutdown.clone();
            let current_gen = session_gen;
            tokio::spawn(async move {
                log::info!("iroh sender: accept loop started (gen={current_gen})");
                loop {
                    if shut.load(Ordering::Relaxed)
                        || camera_state()
                            .lock()
                            .map(|state| state.generation != current_gen)
                            .unwrap_or(true)
                    {
                        log::info!("iroh sender: shutting down accept loop (gen={current_gen})");
                        ep.close().await;
                        break;
                    }
                    let incoming = match ep.accept().await {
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

                    let (nal_tx, nal_rx) = crossbeam_channel::bounded::<Vec<u8>>(256);
                    {
                        let mut guard = camera_state()
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if let Some(ref mut s) = guard.sender {
                            for nal in &s.buffer {
                                let _ = nal_tx.send(nal.clone());
                            }
                            s.nal_txs.push(nal_tx);
                        }
                    }

                    let s = shut.clone();
                    let flush_gen = current_gen;
                    let (mut send, _recv) = match conn.open_bi().await {
                        Ok(s) => s,
                        Err(e) => {
                            log::warn!("iroh sender: open_bi failed: {e}");
                            continue;
                        }
                    };
                    log::info!("iroh sender: stream opened for viewer");
                    tokio::spawn(async move {
                        loop {
                            if s.load(Ordering::Relaxed)
                                || camera_state()
                                    .lock()
                                    .map(|state| state.generation != flush_gen)
                                    .unwrap_or(true)
                            {
                                break;
                            }
                            match nal_rx.try_recv() {
                                Ok(nal) => {
                                    let len = (nal.len() as u32).to_be_bytes();
                                    let mut p = Vec::with_capacity(4 + nal.len());
                                    p.extend_from_slice(&len);
                                    p.extend_from_slice(&nal);
                                    if send.write_all(&p).await.is_err() {
                                        break;
                                    }
                                }
                                Err(crossbeam_channel::TryRecvError::Empty) => {
                                    tokio::time::sleep(web_time::Duration::from_millis(1)).await;
                                }
                                Err(crossbeam_channel::TryRecvError::Disconnected) => break,
                            }
                        }
                        log::info!("iroh sender: viewer disconnected");
                    });
                }
                log::info!("iroh sender: accept loop ended (gen={current_gen})");
            });

            Ok::<_, String>(addr_json)
        })?;
        let jbytes = env
            .byte_array_from_slice(&addr_json)
            .map_err(|e| format!("{e}"))?;
        Ok::<_, String>(jbytes.into_raw())
    }));
    match result {
        Ok(Ok(raw)) => raw,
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
pub extern "system" fn Java_ee_felrax_android_CameraSender_stopNode(_env: JNIEnv, _class: JClass) {
    if let Ok(mut guard) = camera_state().lock() {
        guard.generation = guard.generation.saturating_add(1);
        if let Some(ref s) = guard.sender {
            s.shutdown.store(true, Ordering::SeqCst);
        }
        guard.sender = None;
    }
    log::info!("iroh sender: stopNode done");
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_sendNalNative(
    env: JNIEnv,
    _class: JClass,
    bytes: JByteArray,
) {
    let nal = match env.convert_byte_array(&bytes) {
        Ok(v) => v,
        Err(_) => return,
    };
    if let Ok(mut guard) = camera_state().lock() {
        if let Some(ref mut s) = guard.sender {
            let count = s.sent_count;
            if count == 0 || count % 100 == 0 {
                log::info!("iroh sender: queue NAL #{count} ({} bytes)", nal.len());
            }
            s.nal_txs.retain(|tx| tx.try_send(nal.clone()).is_ok());
            s.buffer.push(nal);
            if s.buffer.len() > 300 {
                s.buffer.remove(0);
            }
            s.sent_count = count + 1;
        }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_getTargetFps(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .fps
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_getTargetBitrate(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .bitrate
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_getTargetWidth(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .width
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_getTargetHeight(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .height
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_isFrontCamera(
    _env: JNIEnv,
    _class: JClass,
) -> bool {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .front_camera
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_getIFrameInterval(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .settings
        .iframe_interval
}

#[cfg(target_os = "android")]
pub fn configure_camera(fps: i32, bitrate: i32, width: i32, height: i32, front: bool, iframe: i32) {
    let mut s = camera_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    s.settings.fps = fps;
    s.settings.bitrate = bitrate;
    s.settings.width = width;
    s.settings.height = height;
    s.settings.front_camera = front;
    s.settings.iframe_interval = iframe;
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_setMaxFps(
    _env: JNIEnv,
    _class: JClass,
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
pub extern "system" fn Java_ee_felrax_android_CameraSender_pushPreviewNal(
    env: JNIEnv,
    _class: JClass,
    nal: jni::objects::JByteArray,
) {
    let bytes = match env.convert_byte_array(&nal) {
        Ok(v) => v,
        Err(_) => return,
    };
    push_preview_nal(bytes);
}

#[cfg(target_os = "android")]
use crate::platform::jni::with_env;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_storeDecoderClass(
    env: JNIEnv,
    _class: JClass,
    cls: JClass,
) {
    match env.new_global_ref(cls) {
        Ok(r) => {
            log::info!("HardwareDecoder class stored");
            if let Ok(mut state) = camera_state().lock() {
                state.decoder_class = Some(r);
            }
        }
        Err(e) => log::error!("storeDecoderClass: new_global_ref failed: {e}"),
    }
}

#[cfg(target_os = "android")]
pub fn hw_decoder_create(width: i32, height: i32) -> i64 {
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
            match env.call_static_method(&cls, "create", "(II)J", &[width.into(), height.into()]) {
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
                &cls,
                "pushNal",
                "(J[B)Z",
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
        let result = match env.call_static_method(&cls, "pullFrame", "(J)[B", &[handle.into()]) {
            Ok(result) => result,
            Err(_) => return Ok(None),
        };
        let obj = match result.l() {
            Ok(obj) => obj,
            Err(_) => return Ok(None),
        };
        let arr: JByteArray = JByteArray::from(obj);
        Ok(env.convert_byte_array(arr).ok())
    })
    .ok()
    .flatten()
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
        let _ = env.call_static_method(&cls, "release", "(J)V", &[handle.into()]);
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

pub const GRPC_HOST: &str = "212.227.39.208";
pub const GRPC_PORT: i32 = 50051;

#[cfg(target_os = "android")]
pub fn start_capture(stream_uid: &str, mode: &str) {
    if let Err(e) = call_capture("start", Some((stream_uid, mode))) {
        log::error!("camera start_capture: {e}");
    }
}

#[cfg(target_os = "android")]
pub fn stop_capture(mode: &str) {
    if let Err(e) = call_capture("stop", Some((mode, ""))) {
        log::error!("camera stop_capture: {e}");
    }
}

#[cfg(target_os = "android")]
fn call_capture(method: &str, args: Option<(&str, &str)>) -> Result<(), String> {
    with_activity(|env, activity| {
        let class = find_app_class(env, "ee.felrax.android.CameraCapture")?;
        match args {
            Some((uid_or_mode, mode)) if method == "start" => {
                let mode_jstr = env.new_string(mode).map_err(|e| format!("{e:?}"))?;
                let host_jstr = env.new_string(GRPC_HOST).map_err(|e| format!("{e:?}"))?;
                let uid_jstr = env.new_string(uid_or_mode).map_err(|e| format!("{e:?}"))?;
                env.call_static_method(
                        class,
                        "start",
                        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;)V",
                        &[
                            JValue::Object(&activity),
                            JValue::Object(&mode_jstr),
                            JValue::Object(&host_jstr),
                            JValue::Int(GRPC_PORT),
                            JValue::Object(&uid_jstr),
                        ],
                    ).map_err(|e| format!("CameraCapture.start failed: {e:?}"))?;
            }
            Some((_mode, _)) => {
                env.call_static_method(class, "stop", "()V", &[])
                    .map_err(|e| format!("CameraCapture.stop failed: {e:?}"))?;
            }
            None => {
                env.call_static_method(class, method, "()V", &[])
                    .map_err(|e| format!("CameraCapture.{method} failed: {e:?}"))?;
            }
        }
        Ok(())
    })
}
