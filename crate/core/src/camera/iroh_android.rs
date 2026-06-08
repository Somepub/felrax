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
    fps: 30,
    bitrate: 4_000_000,
    width: 640,
    height: 480,
    front_camera: false,
    iframe_interval: 2,
});

#[cfg(target_os = "android")]
static STATE: Mutex<Option<SenderState>> = Mutex::new(None);

#[cfg(target_os = "android")]
struct SenderState {
    nal_tx: crossbeam_channel::Sender<Vec<u8>>,
    buffer: Vec<Vec<u8>>,
    sent_count: u64,
    shutdown: Arc<AtomicBool>,
}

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

            let shutdown = Arc::new(AtomicBool::new(false));
            let (nal_tx, nal_rx) = crossbeam_channel::bounded::<Vec<u8>>(256);
            {
                let mut guard = STATE.lock().unwrap();
                *guard = Some(SenderState {
                    nal_tx,
                    buffer: Vec::new(),
                    sent_count: 0,
                    shutdown: shutdown.clone(),
                });
            }

            // Accept loop — only need to accept ONE connection
            let shut = shutdown.clone();
            tokio::spawn(async move {
                log::info!("iroh sender: accept loop started");
                // Wait for first (and only) incoming connection
                let conn = loop {
                    if shut.load(Ordering::Relaxed) {
                        return;
                    }
                    match ep.accept().await {
                        Some(incoming) => {
                            log::info!("iroh sender: got incoming");
                            match incoming.await {
                                Ok(conn) => break conn,
                                Err(e) => log::warn!("iroh sender: incoming failed: {e}"),
                            }
                        }
                        None => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
                    }
                };
                log::info!(
                    "iroh sender: connected, remote={}",
                    conn.remote_id().fmt_short()
                );
                match conn.open_bi().await {
                    Ok((mut send, _recv)) => {
                        log::info!("iroh sender: stream opened");
                        // Drain buffered NALs (take buffer, drop lock, then send)
                        let buf = if let Ok(mut guard) = STATE.lock() {
                            if let Some(ref mut s) = *guard {
                                std::mem::take(&mut s.buffer)
                            } else {
                                Vec::new()
                            }
                        } else {
                            Vec::new()
                        };
                        for nal in &buf {
                            let len = (nal.len() as u32).to_be_bytes();
                            let mut p = Vec::with_capacity(4 + nal.len());
                            p.extend_from_slice(&len);
                            p.extend_from_slice(&nal);
                            let _ = send.write_all(&p).await;
                        }
                        // Flush task: writes each NAL immediately.
                        let s = shut.clone();
                        tokio::spawn(async move {
                            loop {
                                if s.load(Ordering::Relaxed) {
                                    break;
                                }
                                match nal_rx.try_recv() {
                                    Ok(nal) => {
                                        let len = (nal.len() as u32).to_be_bytes();
                                        let mut p = Vec::with_capacity(4 + nal.len());
                                        p.extend_from_slice(&len);
                                        p.extend_from_slice(&nal);
                                        if send.write_all(&p).await.is_err() {
                                            return;
                                        }
                                    }
                                    Err(crossbeam_channel::TryRecvError::Empty) => {
                                        tokio::time::sleep(std::time::Duration::from_millis(1))
                                            .await;
                                    }
                                    Err(crossbeam_channel::TryRecvError::Disconnected) => return,
                                }
                            }
                        });
                        log::info!("iroh sender: ready");
                        while !shut.load(Ordering::Relaxed) {
                            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                        }
                    }
                    Err(e) => log::warn!("iroh sender: open_bi failed: {e}"),
                }
                log::info!("iroh sender: accept loop ended");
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
    if let Ok(guard) = STATE.lock() {
        if let Some(ref s) = *guard {
            s.shutdown.store(true, Ordering::Relaxed);
        }
    }
    // Replace state with fresh one (drops old SenderState, disconnecting the channel)
    let (tx, _rx) = crossbeam_channel::bounded::<Vec<u8>>(1);
    if let Ok(mut guard) = STATE.lock() {
        *guard = Some(SenderState {
            nal_tx: tx,
            buffer: Vec::new(),
            sent_count: 0,
            shutdown: Arc::new(AtomicBool::new(true)),
        });
    }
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
            // Push to channel. With 256 capacity this should never block;
            // if it does, blocking is better than dropping keyframe data.
            let _ = s.nal_tx.send(nal);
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
