use crossbeam_channel::Sender;
use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const ALPN: &[u8] = b"felrax-video";

pub fn run_receiver(
    sender_uid: String,
    ticket_bytes: Vec<u8>,
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
    stop: Arc<AtomicBool>,
) {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            log::error!("[{sender_uid}] tokio: {e}");
            return;
        }
    };
    rt.block_on(async {
        if let Err(e) = receive(&ticket_bytes, &sender_uid, &frame_tx, &stop).await {
            log::error!("[{sender_uid}] receiver error: {e:#}");
        }
    });
}

/// FFmpeg detection result: path and hwaccel type
struct FfmpegInfo {
    path: std::path::PathBuf,
    hwaccel: &'static str,
}

/// Check if FFmpeg is available and supports hardware decode.
/// Checks system PATH first, then sidecar location.
fn check_ffmpeg_hw() -> Option<FfmpegInfo> {
    use std::process::Command;
    use std::sync::OnceLock;

    static FFMPEG_CHECKED: OnceLock<Option<FfmpegInfo>> = OnceLock::new();

    FFMPEG_CHECKED
        .get_or_init(|| {
            // Try common locations: system PATH, common install paths, then sidecar path
            let mut paths_to_try: Vec<std::path::PathBuf> = vec![
                "ffmpeg".into(),
                "C:\\ffmpeg\\bin\\ffmpeg.exe".into(),
                "C:\\Program Files\\ffmpeg\\bin\\ffmpeg.exe".into(),
            ];
            #[cfg(target_os = "android")]
            {
                // Android internal storage (where FelraxApp.extractFfmpeg places the binary)
                paths_to_try.push(std::path::PathBuf::from(
                    "/data/data/ee.felrax.android/files/ffmpeg",
                ));
                // Also try common NDK-sidecar location
                paths_to_try.push("libffmpeg.so".into());
            }
            paths_to_try.push(ffmpeg_sidecar::paths::ffmpeg_path());

            for ffmpeg_path in paths_to_try {
                let output = match Command::new(&ffmpeg_path).args(["-hwaccels"]).output() {
                    Ok(o) => o,
                    Err(_) => continue,
                };

                let stdout = String::from_utf8_lossy(&output.stdout);
                log::info!(
                    "FFmpeg found at {:?}, hwaccels: {}",
                    ffmpeg_path,
                    stdout.replace('\n', " ")
                );

                // Prefer platform-native hwaccel
                #[cfg(target_os = "android")]
                if stdout.contains("mediacodec") {
                    return Some(FfmpegInfo {
                        path: ffmpeg_path,
                        hwaccel: "mediacodec",
                    });
                }
                // Windows GPU
                if stdout.contains("cuda") {
                    return Some(FfmpegInfo {
                        path: ffmpeg_path,
                        hwaccel: "cuda",
                    });
                }
                if stdout.contains("d3d11va") {
                    return Some(FfmpegInfo {
                        path: ffmpeg_path,
                        hwaccel: "d3d11va",
                    });
                }
                if stdout.contains("dxva2") {
                    return Some(FfmpegInfo {
                        path: ffmpeg_path,
                        hwaccel: "dxva2",
                    });
                }

                // FFmpeg found but no GPU accel
                log::info!("FFmpeg found but no GPU hwaccel available");
                return None;
            }

            None
        })
        .as_ref()
        .map(|info| FfmpegInfo {
            path: info.path.clone(),
            hwaccel: info.hwaccel,
        })
}

/// Decode using FFmpeg with hardware acceleration.
/// Returns None if FFmpeg decode fails (caller should fallback to software).
fn decode_loop_ffmpeg(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
    ffmpeg_info: &FfmpegInfo,
) -> bool {
    use ffmpeg_sidecar::child::FfmpegChild;
    use ffmpeg_sidecar::command::FfmpegCommand;
    use ffmpeg_sidecar::event::{FfmpegEvent, OutputVideoFrame};
    use std::io::Write;

    let uid = sender_uid.to_string();
    let hwaccel = ffmpeg_info.hwaccel;
    log::info!(
        "[{uid}] starting FFmpeg decode with hwaccel={hwaccel} path={:?}",
        ffmpeg_info.path
    );

    // Build FFmpeg command: read h264 from stdin, output raw RGB24 frames to stdout
    // We manually specify args because rawvideo() helper conflicts with pipe_stdout()
    let mut cmd = FfmpegCommand::new_with_path(&ffmpeg_info.path);
    cmd.hwaccel(hwaccel)
        .format("h264")
        .input("pipe:0") // stdin
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);

    let mut ffmpeg: FfmpegChild = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            log::warn!("[{uid}] FFmpeg spawn failed: {e}");
            return false;
        }
    };

    let mut stdin = match ffmpeg.take_stdin() {
        Some(s) => s,
        None => {
            log::warn!("[{uid}] FFmpeg stdin not available");
            return false;
        }
    };

    // Spawn thread to feed NALs to FFmpeg stdin
    let nal_rx_clone = nal_rx.clone();
    let stop_clone = stop.clone();
    let uid_clone = uid.clone();
    let feeder = std::thread::spawn(move || {
        let mut total_written: u64 = 0;
        let mut nal_count: u64 = 0;
        loop {
            if stop_clone.load(Ordering::Relaxed) {
                break;
            }
            match nal_rx_clone.recv_timeout(Duration::from_millis(50)) {
                Ok(nal) => {
                    nal_count += 1;
                    if nal_count == 1 {
                        log::info!(
                            "[{uid_clone}] FFmpeg feeder got first NAL ({} bytes)",
                            nal.len()
                        );
                    }
                    if nal_count % 100 == 0 {
                        log::debug!(
                            "[{uid_clone}] FFmpeg feeder: {nal_count} NALs, {total_written} bytes"
                        );
                    }
                    let nal_data = &nal[4..]; // skip length prefix
                    // Write Annex B start code + NAL
                    if stdin.write_all(&[0, 0, 0, 1]).is_err() {
                        break;
                    }
                    if stdin.write_all(nal_data).is_err() {
                        break;
                    }
                    total_written += 4 + nal_data.len() as u64;
                }
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            }
        }
        drop(stdin);
        log::info!(
            "[{uid_clone}] FFmpeg feeder done, wrote {total_written} bytes, {nal_count} NALs"
        );
    });

    // Read decoded frames from FFmpeg
    let mut frame_count: u64 = 0;
    let start = Instant::now();
    let mut last_fps_log = start;
    let mut last_fps_count: u64 = 0;
    let mut last_res = (0u32, 0u32);

    let iter = ffmpeg.iter().expect("ffmpeg iter");
    for event in iter {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        match event {
            FfmpegEvent::OutputFrame(OutputVideoFrame {
                data,
                width,
                height,
                ..
            }) => {
                last_res = (width, height);
                let _ = frame_tx.try_send(crate::rtp_receiver::RgbaFrame {
                    width: width as usize,
                    height: height as usize,
                    rgba: data,
                });
                frame_count += 1;

                let now = Instant::now();
                let elapsed = now.duration_since(last_fps_log).as_secs_f64();
                if elapsed >= 2.0 {
                    let fps = (frame_count - last_fps_count) as f64 / elapsed;
                    log::info!(
                        "[{uid}] FFmpeg decoded={frame_count} fps={fps:.1} res={}x{} hw={hwaccel}",
                        last_res.0,
                        last_res.1
                    );
                    last_fps_log = now;
                    last_fps_count = frame_count;
                }
            }
            FfmpegEvent::Log(_level, msg) => {
                log::debug!("[{uid}] FFmpeg: {msg}");
            }
            FfmpegEvent::Error(e) => {
                log::warn!("[{uid}] FFmpeg error: {e}");
            }
            _ => {}
        }
    }

    let _ = feeder.join();

    let total_s = start.elapsed().as_secs_f64();
    log::info!(
        "[{uid}] FFmpeg decode ended, frames={frame_count} avg_fps={:.1} hw={hwaccel}",
        frame_count as f64 / total_s.max(0.001)
    );

    frame_count > 0
}

/// Software decode fallback using rust_h264.
pub fn decode_loop_software(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
) {
    use rust_h264::decoder::Decoder;
    use rust_h264::nal::{NalUnit, NalUnitType};

    let mut decoder = Decoder::new();
    let mut frame_count: u64 = 0;
    let mut error_count: u64 = 0;
    let mut nalu_count: u64 = 0;
    let uid = sender_uid.to_string();
    let start = Instant::now();
    let mut last_fps_log = start;
    let mut last_fps_count: u64 = 0;
    log::info!("[{uid}] software decode (rust_h264)");

    loop {
        if stop.load(Ordering::Relaxed) {
            log::info!("[{uid}] decoder stop flag set, exiting");
            break;
        }
        match nal_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(nal) => {
                nalu_count += 1;
                let nal_data = &nal[4..];

                if nal_data.is_empty() {
                    continue;
                }
                let header = nal_data[0];
                let nal_ref_idc = (header >> 5) & 0x3;
                let nal_unit_type = NalUnitType::from(header & 0x1F);
                let payload = &nal_data[1..];
                let rbsp = remove_epb(payload);
                let unit = NalUnit {
                    nal_ref_idc,
                    nal_unit_type,
                    rbsp: Cow::Owned(rbsp),
                };
                match decoder.decode_nal(&unit) {
                    Ok(Some(frame)) => {
                        if frame_tx.is_full() {
                            continue;
                        }
                        let w = frame.width as usize;
                        let h = frame.height as usize;
                        let rgba = yuv_to_rgba(&frame.y, &frame.u, &frame.v, w, h);
                        let _ = frame_tx.try_send(crate::rtp_receiver::RgbaFrame {
                            width: w,
                            height: h,
                            rgba,
                        });
                        frame_count += 1;
                        let now = Instant::now();
                        let elapsed = now.duration_since(last_fps_log).as_secs_f64();
                        if elapsed >= 2.0 {
                            let fps = (frame_count - last_fps_count) as f64 / elapsed;
                            log::info!(
                                "[{uid}] software decoded={frame_count} fps={fps:.1} nalus={nalu_count} errs={error_count} res={w}x{h}"
                            );
                            last_fps_log = now;
                            last_fps_count = frame_count;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        error_count += 1;
                        if error_count <= 3 || error_count % 200 == 0 {
                            log::warn!(
                                "rust_h264 [{uid}] err=#{error_count} nalus=#{nalu_count}: {e:?}"
                            );
                        }
                    }
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                log::info!("[{uid}] NAL channel disconnected, decoder exiting");
                break;
            }
        }
    }
    let total_s = start.elapsed().as_secs_f64();
    log::info!(
        "[{uid}] software decode ended, frames={frame_count} nalus={nalu_count} errors={error_count} avg_fps={:.1}",
        frame_count as f64 / total_s.max(0.001)
    );
}

/// Main decode loop: try FFmpeg GPU, Android MediaCodec, then software.
pub fn decode_loop(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
) {
    log::info!("[{sender_uid}] decode_loop started");

    // Try FFmpeg hardware acceleration first (works on all platforms if available)
    if let Some(ffmpeg_info) = check_ffmpeg_hw() {
        log::info!(
            "[{sender_uid}] FFmpeg hwaccel available: {} at {:?}",
            ffmpeg_info.hwaccel,
            ffmpeg_info.path
        );
        if decode_loop_ffmpeg(
            nal_rx.clone(),
            frame_tx.clone(),
            sender_uid,
            stop.clone(),
            &ffmpeg_info,
        ) {
            return;
        }
        log::warn!("[{sender_uid}] FFmpeg decode failed, falling back");
    }

    // Android: try hardware MediaCodec next
    #[cfg(target_os = "android")]
    if decode_loop_android_hw(nal_rx.clone(), frame_tx.clone(), sender_uid, stop.clone()) {
        return;
    }

    // Fallback to software decode
    log::info!("[{sender_uid}] using software decode");
    decode_loop_software(nal_rx, frame_tx, sender_uid, stop);
}

/// Android MediaCodec hardware decode via JNI.
#[cfg(target_os = "android")]
fn decode_loop_android_hw(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<crate::rtp_receiver::RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
) -> bool {
    use felrax_core::camera::iroh_android::{
        hw_decoder_create, hw_decoder_pull, hw_decoder_push, hw_decoder_release,
    };
    use std::time::Duration;

    let uid = sender_uid.to_string();
    log::info!("[{uid}] trying Android MediaCodec decoder");

    // Skip SPS parsing — just use a guess, MediaCodec figures it out
    let (width, height) = (640, 480);
    log::info!("[{uid}] creating MediaCodec decoder {width}x{height}");

    let handle = hw_decoder_create(width, height);
    if handle == 0 {
        log::warn!("[{uid}] MediaCodec decoder creation failed");
        return false;
    }

    let mut frame_count: u64 = 0;
    let start = Instant::now();
    let mut last_fps_log = start;
    let mut last_fps_count: u64 = 0;

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        // Feed ALL pending NALs first (don't starve the decoder)
        let mut pushed = 0u64;
        loop {
            match nal_rx.try_recv() {
                Ok(nal) => {
                    let data = &nal[4..];
                    let mut annex_b = Vec::with_capacity(4 + data.len());
                    annex_b.extend_from_slice(&[0, 0, 0, 1]);
                    annex_b.extend_from_slice(data);
                    if hw_decoder_push(handle, &annex_b) {
                        pushed += 1;
                    }
                }
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => break,
            }
        }
        if pushed > 0 {
            log::debug!("[{uid}] fed {pushed} NALs to decoder");
        }

        // Pull decoded frames (now that all NALs are fed)
        while let Some(rgba) = hw_decoder_pull(handle) {
            if rgba.len() < 8 {
                continue;
            }
            let w = u32::from_be_bytes([rgba[0], rgba[1], rgba[2], rgba[3]]) as usize;
            let h = u32::from_be_bytes([rgba[4], rgba[5], rgba[6], rgba[7]]) as usize;
            if w == 0 || h == 0 || w > 4096 || h > 4096 {
                continue;
            }
            let frame_data = rgba[8..].to_vec();
            if !frame_tx.is_full() {
                let _ = frame_tx.try_send(crate::rtp_receiver::RgbaFrame {
                    width: w,
                    height: h,
                    rgba: frame_data,
                });
            }
            frame_count += 1;

            let now = Instant::now();
            let elapsed = now.duration_since(last_fps_log).as_secs_f64();
            if elapsed >= 2.0 {
                let fps = (frame_count - last_fps_count) as f64 / elapsed;
                log::info!("[{uid}] MediaCodec decoded={frame_count} fps={fps:.1}");
                last_fps_log = now;
                last_fps_count = frame_count;
            }
        }
    }

    hw_decoder_release(handle);
    let total_s = start.elapsed().as_secs_f64();
    log::info!(
        "[{uid}] MediaCodec decode ended, frames={frame_count} avg_fps={:.1}",
        frame_count as f64 / total_s.max(0.001)
    );
    frame_count > 0
}

/// Remove H.264 emulation prevention bytes (0x03 after 0x00 0x00).
fn remove_epb(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if i + 2 < data.len() && data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 3 {
            out.push(0);
            out.push(0);
            i += 3;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

/// Convert YUV 4:2:0 to RGBA using ITU-R BT.601.
fn yuv_to_rgba(y: &[u8], u: &[u8], v: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; width * height * 4];
    let cw = width / 2;
    for row in 0..height {
        for col in 0..width {
            let y_val = y[row * width + col] as i32;
            let u_val = u[(row / 2) * cw + col / 2] as i32 - 128;
            let v_val = v[(row / 2) * cw + col / 2] as i32 - 128;
            // BT.601: R = 1.164*(Y-16) + 1.596*(V-128)
            let r = ((298 * (y_val - 16) + 409 * v_val + 128) >> 8).clamp(0, 255) as u8;
            let g =
                ((298 * (y_val - 16) - 100 * u_val - 208 * v_val + 128) >> 8).clamp(0, 255) as u8;
            let b = ((298 * (y_val - 16) + 516 * u_val + 128) >> 8).clamp(0, 255) as u8;
            let idx = (row * width + col) * 4;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 255;
        }
    }
    rgba
}

async fn receive(
    ticket_bytes: &[u8],
    sender_uid: &str,
    frame_tx: &Sender<crate::rtp_receiver::RgbaFrame>,
    stop: &Arc<AtomicBool>,
) -> anyhow::Result<()> {
    use anyhow::Context;
    let addr: iroh::EndpointAddr = serde_json::from_slice(ticket_bytes).context("parse addr")?;
    log::info!(
        "[{sender_uid}] ticket id={} relays={} ips={}",
        addr.id.fmt_short(),
        addr.relay_urls().count(),
        addr.ip_addrs().count()
    );
    for url in addr.relay_urls() {
        log::info!("[{sender_uid}] relay url: {url}");
    }
    for ip in addr.ip_addrs() {
        log::info!("[{sender_uid}] direct ip: {ip:?}");
    }

    log::info!("[{sender_uid}] connecting (building endpoint)");
    let endpoint = iroh::endpoint::Endpoint::builder(iroh::endpoint::presets::N0)
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
        .context("bind")?;

    // DIAGNOSTIC: log both node IDs to find "Connecting to ourself" cause
    log::info!(
        "[{sender_uid}] my_node={} target_node={}",
        endpoint.addr().id.fmt_short(),
        addr.id.fmt_short()
    );

    log::info!("[{sender_uid}] connecting to sender (timeout 60s)");
    let conn = tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(60), endpoint.connect(addr, ALPN)) => {
            result
                .context("connect timed out after 60s")?
                .context("connect")?
        }
        _ = async {
            loop {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if stop.load(Ordering::Relaxed) {
                    break;
                }
            }
        } => {
            anyhow::bail!("stopped during connect");
        }
    };
    log::info!("[{sender_uid}] connected");

    let accept_start = Instant::now();
    let (send, mut recv) = loop {
        if stop.load(Ordering::Relaxed) {
            anyhow::bail!("stopped during accept_bi");
        }
        if accept_start.elapsed() > Duration::from_secs(30) {
            anyhow::bail!("accept_bi overall timeout (30s)");
        }
        match tokio::time::timeout(Duration::from_secs(10), conn.accept_bi()).await {
            Ok(Ok(streams)) => {
                log::info!("[{sender_uid}] stream accepted");
                break streams;
            }
            Ok(Err(e)) => {
                log::warn!("[{sender_uid}] accept_bi error: {e}, retrying...");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(_) => {
                log::warn!("[{sender_uid}] accept_bi timed out, retrying...");
            }
        }
    };
    let _ = &send;

    let (nal_tx, nal_rx) = crossbeam_channel::bounded::<Vec<u8>>(256);
    let ft = frame_tx.clone();
    let uid = sender_uid.to_string();
    let st = stop.clone();
    std::thread::spawn(move || decode_loop(nal_rx, ft, &uid, st));

    let mut buf: Vec<u8> = Vec::with_capacity(65536);
    let mut read_buf = vec![0u8; 65536];
    let mut recv_bytes: u64 = 0;
    let mut last_recv_log = std::time::Instant::now();
    loop {
        let read_res = tokio::time::timeout(Duration::from_secs(15), recv.read(&mut read_buf))
            .await
            .context("timed out waiting for data from sender (15s)")?;
        match read_res.context("read")? {
            Some(0) => continue,
            Some(n) => {
                recv_bytes += n as u64;
                buf.extend_from_slice(&read_buf[..n]);
            }
            None => {
                log::info!("[{sender_uid}] stream closed by remote (read returned None)");
                break;
            }
        }
        if stop.load(Ordering::Relaxed) {
            log::info!("[{sender_uid}] stop flag set, exiting receive loop");
            break;
        }
        let mut nal_count: u64 = 0;
        while buf.len() >= 4 {
            let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            if len == 0 || buf.len() < 4 + len {
                break;
            }
            let nal = buf.drain(..4 + len).collect::<Vec<_>>();
            let _ = nal_tx.send(nal);
            nal_count += 1;
        }
        let elapsed = last_recv_log.elapsed().as_secs_f64();
        if nal_count > 0 && elapsed >= 2.0 {
            log::info!(
                "[{sender_uid}] recv {} bytes, {} kB/s ({} NALs total)",
                recv_bytes,
                (recv_bytes as f64 / elapsed / 1000.0) as u64,
                nal_count
            );
            recv_bytes = 0;
            last_recv_log = std::time::Instant::now();
        }
    }
    drop(nal_tx);
    log::info!("[{sender_uid}] receive ended, NAL channel dropped");
    Ok(())
}
