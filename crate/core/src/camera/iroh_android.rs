use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

#[cfg(target_os = "android")]
use iroh::Watcher as _;
#[cfg(target_os = "android")]
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass},
    sys::jbyteArray,
};

static IROH_RT: std::sync::LazyLock<tokio::runtime::Runtime> =
    std::sync::LazyLock::new(|| tokio::runtime::Runtime::new().unwrap());

#[cfg(target_os = "android")]
pub struct IrohSettings {
    pub fps: i32,
    pub bitrate: i32,
    pub width: i32,
    pub height: i32,
    pub front_camera: bool,
    pub iframe_interval: i32, // seconds between IDR keyframes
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
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_startNode(
    env: JNIEnv,
    _class: JClass,
) -> jbyteArray {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let rt = &*IROH_RT;
        let addr_json = rt.block_on(async {
            let ep = iroh::endpoint::Endpoint::builder(iroh::endpoint::presets::N0)
                .alpns(vec![b"felrax-video".to_vec()])
                .bind()
                .await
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

            // Stop any previous session first
            if let Ok(guard) = STATE.lock() {
                if let Some(ref s) = *guard {
                    s.shutdown.store(true, Ordering::SeqCst);
                }
            }
            // Brief grace period for old tasks to notice shutdown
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

            // Accept loop — accepts multiple viewers
            let shut = shutdown.clone();
            let current_gen = session_gen;
            tokio::spawn(async move {
                log::info!("iroh sender: accept loop started (gen={current_gen})");
                loop {
                    if shut.load(Ordering::Relaxed)
                        || GENERATION.load(Ordering::SeqCst) != current_gen
                    {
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
                            // Send buffered NALs to new viewer
                            for nal in &s.buffer {
                                let _ = nal_tx.send(nal.clone());
                            }
                            s.nal_txs.push(nal_tx);
                        }
                    }

                    let s = shut.clone();
                    let flush_gen = current_gen;
                    // Open stream first (not inside spawn — receiver waits for this)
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
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_stopNode(
    _env: JNIEnv,
    _class: JClass,
) {
    // Increment generation to signal all tasks to exit
    let _new_gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    if let Ok(guard) = STATE.lock() {
        if let Some(ref s) = *guard {
            s.shutdown.store(true, Ordering::SeqCst);
        }
    }
    // Clear state entirely
    if let Ok(mut guard) = STATE.lock() {
        *guard = None;
    }
    log::info!("iroh sender: stopNode done");
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_sendNalNative(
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
            // Broadcast to all connected viewers (non-blocking — drop if slow)
            s.nal_txs.retain(|tx| tx.try_send(nal.clone()).is_ok());
            s.buffer.push(nal);
            if s.buffer.len() > 300 {
                s.buffer.remove(0);
            }
            s.sent_count = count + 1;
        }
    }
}

// ── Settings JNI getters (called by Kotlin before starting camera) ────────

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_getTargetFps(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    SETTINGS.lock().unwrap().fps
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_getTargetBitrate(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    SETTINGS.lock().unwrap().bitrate
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_getTargetWidth(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    SETTINGS.lock().unwrap().width
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_getTargetHeight(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    SETTINGS.lock().unwrap().height
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_isFrontCamera(
    _env: JNIEnv,
    _class: JClass,
) -> bool {
    SETTINGS.lock().unwrap().front_camera
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_getIFrameInterval(
    _env: JNIEnv,
    _class: JClass,
) -> i32 {
    SETTINGS.lock().unwrap().iframe_interval
}

/// Called from the Rust UI to update camera settings (shared by RTP and IROH).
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

/// Max FPS reported by Android camera hardware. Used to cap the UI slider.
#[cfg(target_os = "android")]
static MAX_FPS: Mutex<i32> = Mutex::new(30);

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_setMaxFps(
    _env: JNIEnv,
    _class: JClass,
    max_fps: i32,
) {
    *MAX_FPS.lock().unwrap() = max_fps;
    log::info!("Camera max FPS reported: {max_fps}");
}

/// Returns the device's maximum supported camera FPS. Defaults to 30.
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

/// JNI: push an encoded NAL unit for local camera preview.
/// Called from Kotlin encode loop (both RTP and IROH).
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_pushPreviewNal(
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

// ── Hardware Decoder JNI bridge (MediaCodec) ─────────────────────────────

#[cfg(target_os = "android")]
use crate::util::jni::with_jvm;

#[cfg(target_os = "android")]
static DECODER_CLASS: std::sync::OnceLock<jni::objects::GlobalRef> = std::sync::OnceLock::new();

/// Store the HardwareDecoder class reference from Kotlin at startup.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ee_felrax_android_CameraIrohSender_storeDecoderClass(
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

/// Create a MediaCodec H.264 decoder. Returns a handle (0 = failure).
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

/// Push a NAL unit to the decoder.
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

/// Pull a decoded RGBA frame. Returns None if no frame ready.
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

/// Release the decoder.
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

/// Convert NV12 to RGBA — native code, 10x faster than Kotlin.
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
