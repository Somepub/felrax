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
static IROH: Mutex<Option<IrohState>> = Mutex::new(None);

#[cfg(target_os = "android")]
struct IrohState {
    send: Option<iroh::endpoint::SendStream>,
    conn: Option<iroh::endpoint::Connection>,
    running: Arc<AtomicBool>,
    buffer: Vec<Vec<u8>>,
    sent_count: u64,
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
            let ep = iroh::endpoint::Endpoint::builder(iroh::endpoint::presets::Minimal)
                .alpns(vec![b"felrax-video".to_vec()])
                .relay_mode(iroh::RelayMode::Default)
                .bind()
                .await
                .map_err(|e| format!("bind: {e}"))?;

            // Wait up to 8 seconds for a relay connection so the EndpointAddr
            // includes a relay URL, giving the receiver a reliable relay path.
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
                        Ok(_addr) => {}
                        Err(_disconnected) => return a,
                    }
                }
            })
            .await
            .unwrap_or_else(|_| {
                log::warn!("iroh sender: timeout waiting for relay, using current addr");
                ep.addr()
            });
            let addr_json = serde_json::to_vec(&addr).map_err(|e| format!("json: {e}"))?;

            // Init / reset IrohState BEFORE spawning the accept task so it
            // can always find it.
            {
                let mut guard = IROH.lock().unwrap();
                if let Some(s) = guard.as_mut() {
                    s.send = None;
                    s.conn = None;
                    s.buffer.clear();
                    s.sent_count = 0;
                } else {
                    *guard = Some(IrohState {
                        send: None,
                        conn: None,
                        running: Arc::new(AtomicBool::new(true)),
                        buffer: Vec::new(),
                        sent_count: 0,
                    });
                }
            }

            let running = Arc::new(AtomicBool::new(true));
            let r = running.clone();
            // Spawn accept loop — keeps running to accept the viewer's connection
            // and holds the Connection alive so the SendStream doesn't get torn down.
            tokio::spawn(async move {
                while r.load(Ordering::Relaxed) {
                    match ep.accept().await {
                        Some(incoming) => match incoming.await {
                            Ok(conn) => {
                                match conn.accept_bi().await {
                                    Ok((mut send, _recv)) => {
                                        // Take buffered NALs while locked, then drop
                                        // the lock before doing async I/O.
                                        let buf = if let Ok(mut guard) = IROH.lock() {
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
                                            let mut pkt = Vec::with_capacity(4 + nal.len());
                                            pkt.extend_from_slice(&len);
                                            pkt.extend_from_slice(&nal);
                                            let _ = send.write_all(&pkt).await;
                                        }
                                        // Store the send stream + connection so
                                        // sendNalNative can use them and the QUIC
                                        // session stays alive.
                                        if let Ok(mut guard) = IROH.lock() {
                                            if let Some(ref mut s) = *guard {
                                                s.send = Some(send);
                                                s.conn = Some(conn);
                                            }
                                        }
                                        log::info!("iroh sender: connected");
                                        // Do NOT break — conn is kept alive in
                                        // IrohState so the QUIC session survives.
                                    }
                                    Err(e) => log::warn!("iroh accept_bi: {e}"),
                                }
                            }
                            Err(e) => log::warn!("iroh incoming: {e}"),
                        },
                        None => {
                            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        }
                    }
                }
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
    if let Ok(mut guard) = IROH.lock() {
        if let Some(ref mut s) = *guard {
            s.running.store(false, Ordering::Relaxed);
            s.send = None;
            s.conn = None;
            s.sent_count = 0;
        }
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
    if let Ok(mut guard) = IROH.lock() {
        if let Some(ref mut s) = *guard {
            // Read counter before borrowing send (avoids double-borrow)
            let count = s.sent_count;
            if let Some(ref mut send) = s.send {
                // First-NAL and periodic log so we can see the encoder is running
                if count == 0 || count % 100 == 0 {
                    log::info!("iroh sender: write NAL #{count} ({} bytes)", nal.len());
                }
                let len = (nal.len() as u32).to_be_bytes();
                let mut pkt = Vec::with_capacity(4 + nal.len());
                pkt.extend_from_slice(&len);
                pkt.extend_from_slice(&nal);
                let rt = &*IROH_RT;
                if let Err(e) = rt.block_on(async { send.write_all(&pkt).await }) {
                    log::error!("iroh sender: write_all failed: {e:#}");
                }
                s.sent_count = count + 1;
            } else {
                let buf_count = s.buffer.len();
                if buf_count == 0 || buf_count % 50 == 0 {
                    log::warn!(
                        "iroh sender: buffering NAL (send not ready), buffer_len={buf_count}"
                    );
                }
                s.buffer.push(nal);
            }
        }
    }
}
