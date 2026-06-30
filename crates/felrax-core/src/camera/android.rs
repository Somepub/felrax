use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

#[cfg(target_os = "android")]
use iroh::Watcher as _;
#[cfg(target_os = "android")]
use jni::{
    JNIEnv,
    objects::{GlobalRef, JByteArray, JClass, JObject, JValue},
    sys::jbyteArray,
};

static IROH_RT: std::sync::LazyLock<tokio::runtime::Runtime> =
    std::sync::LazyLock::new(|| tokio::runtime::Runtime::new().unwrap());

#[cfg(target_os = "android")]
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(target_os = "android")]
pub struct IrohSettings {
    pub fps: i32,
    pub bitrate: i32,
    pub width: i32,
    pub height: i32,
    pub front_camera: bool,
    pub iframe_interval: i32,
}

#[cfg(target_os = "android")]
static SETTINGS: Mutex<IrohSettings> = Mutex::new(IrohSettings {
    fps: 15,
    bitrate: 1_500_000,
    width: 480,
    height: 360,
    front_camera: false,
    iframe_interval: 1,
});

#[cfg(target_os = "android")]
static STATE: Mutex<Option<SenderState>> = Mutex::new(None);

#[cfg(target_os = "android")]
struct SenderState {
    nal_txs: Vec<crossbeam_channel::Sender<Vec<u8>>>,
    buffer: Vec<Vec<u8>>,
    sent_count: u64,
    shutdown: Arc<AtomicBool>,
    generation: u64,
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_startNode(
    env: JNIEnv,
    _class: JClass,
) -> jbyteArray {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let rt = &*IROH_RT;
        let addr_json = rt.block_on(async {
            let ep = tokio::time::timeout(std::time::Duration::from_secs(15), async {
                iroh::endpoint::Endpoint::builder(iroh::endpoint::presets::N0)
                    .clear_address_lookup()
                    .alpns(vec![b"felrax-video".to_vec()])
                    .bind()
                    .await
            })
            .await
            .map_err(|_| "bind timed out (15s)".to_string())?
            .map_err(|e| format!("bind: {e}"))?;

            let addr = tokio::time::timeout(std::time::Duration::from_secs(8), async {
                let mut watcher = ep.watch_addr();
                loop {
                    let a = watcher.get();
                    if a.relay_urls().next().is_some() {
                        log::info!(
                            "iroh sender: relay ready {}",
                            a.relay_urls().next().unwrap()
                        );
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

            if let Ok(guard) = STATE.lock() {
                if let Some(ref s) = *guard {
                    s.shutdown.store(true, Ordering::SeqCst);
                }
            }

            std::thread::sleep(std::time::Duration::from_millis(100));

            let session_gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
            let shutdown = Arc::new(AtomicBool::new(false));
            {
                let mut guard = STATE.lock().unwrap();
                *guard = Some(SenderState {
                    nal_txs: Vec::new(),
                    buffer: Vec::new(),
                    sent_count: 0,
                    shutdown: shutdown.clone(),
                    generation: session_gen,
                });
            }

            let shut = shutdown.clone();
            let current_gen = session_gen;
            tokio::spawn(async move {
                log::info!("iroh sender: accept loop started (gen={current_gen})");
                loop {
                    if shut.load(Ordering::Relaxed)
                        || GENERATION.load(Ordering::SeqCst) != current_gen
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
                            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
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
                        let mut guard = STATE.lock().unwrap();
                        if let Some(ref mut s) = *guard {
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
                                || GENERATION.load(Ordering::SeqCst) != flush_gen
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
                                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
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
    let _new_gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    if let Ok(guard) = STATE.lock() {
        if let Some(ref s) = *guard {
            s.shutdown.store(true, Ordering::SeqCst);
        }
    }
    if let Ok(mut guard) = STATE.lock() {
        *guard = None;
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
    if let Ok(mut guard) = STATE.lock() {
        if let Some(ref mut s) = *guard {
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
    SETTINGS.lock().unwrap().fps
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_getTargetBitrate(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    SETTINGS.lock().unwrap().bitrate
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_getTargetWidth(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    SETTINGS.lock().unwrap().width
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_getTargetHeight(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    SETTINGS.lock().unwrap().height
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_isFrontCamera(
    _env: JNIEnv,
    _class: JClass,
) -> bool {
    SETTINGS.lock().unwrap().front_camera
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_getIFrameInterval(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    SETTINGS.lock().unwrap().iframe_interval
}

#[cfg(target_os = "android")]
pub fn configure_camera(fps: i32, bitrate: i32, width: i32, height: i32, front: bool, iframe: i32) {
    let mut s = SETTINGS.lock().unwrap();
    s.fps = fps;
    s.bitrate = bitrate;
    s.width = width;
    s.height = height;
    s.front_camera = front;
    s.iframe_interval = iframe;
}

#[cfg(target_os = "android")]
static MAX_FPS: Mutex<i32> = Mutex::new(30);

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraSender_setMaxFps(
    _env: JNIEnv,
    _class: JClass,
    max_fps: i32,
) {
    *MAX_FPS.lock().unwrap() = max_fps;
    log::info!("Camera max FPS reported: {max_fps}");
}

pub fn get_max_fps() -> i32 {
    #[cfg(target_os = "android")]
    {
        *MAX_FPS.lock().unwrap()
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
    crate::camera::push_preview_nal(bytes);
}

#[cfg(target_os = "android")]
use crate::util::jni::with_jvm;

#[cfg(target_os = "android")]
static DECODER_CLASS: std::sync::OnceLock<jni::objects::GlobalRef> = std::sync::OnceLock::new();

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
            let _ = DECODER_CLASS.set(r);
        }
        Err(e) => log::error!("storeDecoderClass: new_global_ref failed: {e}"),
    }
}

#[cfg(target_os = "android")]
pub fn hw_decoder_create(width: i32, height: i32) -> i64 {
    let cls = match DECODER_CLASS.get() {
        Some(c) => c,
        None => {
            log::error!("hw_decoder: class not stored");
            return 0;
        }
    };
    with_jvm(|env| {
        match env.call_static_method(cls, "create", "(II)J", &[width.into(), height.into()]) {
            Ok(v) => v.j().unwrap_or(0),
            Err(e) => {
                log::error!("hw_decoder: create failed: {e}");
                0
            }
        }
    })
    .unwrap_or(0)
}

#[cfg(target_os = "android")]
pub fn hw_decoder_push(handle: i64, nal: &[u8]) -> bool {
    let cls = match DECODER_CLASS.get() {
        Some(c) => c,
        None => return false,
    };
    with_jvm(|env| {
        let jnal = match env.byte_array_from_slice(nal) {
            Ok(a) => a,
            Err(_) => return false,
        };
        match env.call_static_method(cls, "pushNal", "(J[B)Z", &[handle.into(), (&jnal).into()]) {
            Ok(v) => v.z().unwrap_or(false),
            Err(_) => false,
        }
    })
    .unwrap_or(false)
}

#[cfg(target_os = "android")]
pub fn hw_decoder_pull(handle: i64) -> Option<Vec<u8>> {
    let cls = DECODER_CLASS.get()?;
    with_jvm(|env| {
        let result = env
            .call_static_method(cls, "pullFrame", "(J)[B", &[handle.into()])
            .ok()?;
        let obj = result.l().ok()?;
        let arr: JByteArray = JByteArray::from(obj);
        env.convert_byte_array(arr).ok()
    })
    .flatten()
}

#[cfg(target_os = "android")]
pub fn hw_decoder_release(handle: i64) {
    let cls = match DECODER_CLASS.get() {
        Some(c) => c,
        None => return,
    };
    with_jvm(|env| {
        let _ = env.call_static_method(cls, "release", "(J)V", &[handle.into()]);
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
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("{e:?}"))?;
    let mut env = vm.attach_current_thread().map_err(|e| format!("{e:?}"))?;
    let activity = unsafe { JObject::from_raw(ctx.context() as jni::sys::jobject) };
    let activity = env.new_global_ref(activity).map_err(|e| format!("{e:?}"))?;

    let cls = load_class(&mut env, &activity, "ee.felrax.android.CameraCapture")?;

    match args {
        Some((uid_or_mode, mode)) if method == "start" => {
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
        Some((_mode, _)) => {
            env.call_static_method(JClass::from(cls), "stop", "()V", &[])
                .map_err(|e| format!("{e:?}"))?;
        }
        None => {
            env.call_static_method(JClass::from(cls), method, "()V", &[])
                .map_err(|e| format!("{e:?}"))?;
        }
    }
    Ok(())
}

#[cfg(target_os = "android")]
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
