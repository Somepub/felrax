//! Decode handling for Felrax core camera.

use crate::camera::RgbaFrame;
use crossbeam_channel::{Receiver, Sender};
use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use web_time::{Duration, Instant};

const MAX_DECODE_WIDTH: usize = 1920;
const MAX_DECODE_HEIGHT: usize = 1080;
const MAX_DECODE_PIXELS: usize = MAX_DECODE_WIDTH * MAX_DECODE_HEIGHT;

fn valid_frame_dimensions(width: usize, height: usize) -> bool {
    width > 0
        && height > 0
        && width <= MAX_DECODE_WIDTH
        && height <= MAX_DECODE_HEIGHT
        && width
            .checked_mul(height)
            .is_some_and(|pixels| pixels <= MAX_DECODE_PIXELS)
}

fn send_latest_frame(
    frame_tx: &Sender<RgbaFrame>,
    frame_rx: &Receiver<RgbaFrame>,
    frame: RgbaFrame,
) {
    match frame_tx.try_send(frame) {
        Ok(()) => {}
        Err(crossbeam_channel::TrySendError::Full(frame)) => {
            while frame_rx.try_recv().is_ok() {}
            let _ = frame_tx.try_send(frame);
        }
        Err(crossbeam_channel::TrySendError::Disconnected(_)) => {}
    }
}

#[derive(Clone)]
pub struct FfmpegInfo {
    pub path: std::path::PathBuf,
    pub hwaccel: &'static str,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub fn check_ffmpeg_hw() -> Option<FfmpegInfo> {
    use std::process::Command;
    use std::sync::OnceLock;
    static FFMPEG_CHECKED: OnceLock<Option<FfmpegInfo>> = OnceLock::new();
    FFMPEG_CHECKED
        .get_or_init(|| {
            let path = std::env::current_exe()
                .ok()
                .and_then(|p| {
                    p.parent().map(|d| {
                        d.join(if cfg!(target_os = "windows") {
                            "ffmpeg.exe"
                        } else {
                            "ffmpeg"
                        })
                    })
                })
                .filter(|p| p.exists())
                .unwrap_or_else(|| {
                    let candidates: &[&str] = if cfg!(target_os = "linux") {
                        &["/usr/bin/ffmpeg", "/usr/local/bin/ffmpeg"]
                    } else if cfg!(target_os = "windows") {
                        &["C:\\ffmpeg\\bin\\ffmpeg.exe"]
                    } else {
                        &[]
                    };
                    candidates
                        .iter()
                        .map(std::path::PathBuf::from)
                        .find(|p| p.exists())
                        .unwrap_or_else(|| std::path::PathBuf::from("ffmpeg"))
                });
            let output = Command::new(&path)
                .args(["-hide_banner", "-hwaccels"])
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }

            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines() {
                let trimmed = line.trim();
                let hw = match trimmed {
                    "videotoolbox" => "videotoolbox",
                    "cuda" => "cuda",
                    "dxva2" => "dxva2",
                    "d3d12va" => "d3d12va",
                    "vulkan" => "vulkan",
                    "vaapi" => "vaapi",
                    "qsv" => "qsv",
                    "opencl" => "opencl",
                    _ => continue,
                };
                log::info!("FFmpeg hwaccel available: {hw}");
                return Some(FfmpegInfo { path, hwaccel: hw });
            }
            None
        })
        .clone()
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub fn decode_loop_ffmpeg(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<RgbaFrame>,
    frame_rx: Receiver<RgbaFrame>,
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

    let mut cmd = FfmpegCommand::new_with_path(&ffmpeg_info.path);
    cmd.hwaccel(hwaccel)
        .format("h264")
        .input("pipe:0")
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

    let nal_rx_clone = nal_rx.clone();
    let stop_clone = stop.clone();
    let uid_clone = uid.clone();

    let feeder = std::thread::spawn(move || {
        let mut total_written: u64 = 0;
        let mut nal_count: u64 = 0;
        loop {
            if !stop_clone.load(Ordering::Relaxed) {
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
                    let Some(nal_data) = nal.get(4..) else {
                        continue;
                    };
                    if nal_data.is_empty() {
                        continue;
                    }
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

    let mut frame_count: u64 = 0;
    let start = Instant::now();
    let mut last_fps_log = start;
    let mut last_fps_count: u64 = 0;
    let iter = match ffmpeg.iter() {
        Ok(iter) => iter,
        Err(error) => {
            log::warn!("[{uid}] unable to start FFmpeg event iterator: {error}");
            let _ = feeder.join();
            return false;
        }
    };

    for event in iter {
        if !stop.load(Ordering::Relaxed) {
            break;
        }
        match event {
            FfmpegEvent::OutputFrame(OutputVideoFrame {
                data,
                width,
                height,
                ..
            }) => {
                let width = width as usize;
                let height = height as usize;
                if valid_frame_dimensions(width, height)
                    && width
                        .checked_mul(height)
                        .and_then(|pixels| pixels.checked_mul(4))
                        == Some(data.len())
                {
                    send_latest_frame(
                        &frame_tx,
                        &frame_rx,
                        RgbaFrame {
                            width,
                            height,
                            rgba: data,
                        },
                    );
                }
                frame_count += 1;
                let now = Instant::now();
                let elapsed = now.duration_since(last_fps_log).as_secs_f64();
                if elapsed >= 2.0 {
                    let fps = (frame_count - last_fps_count) as f64 / elapsed;
                    log::info!(
                        "[{uid}] FFmpeg decoded={frame_count} fps={fps:.1} res={width}x{height} hw={hwaccel}",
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

pub fn decode_loop_software(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<RgbaFrame>,
    frame_rx: Receiver<RgbaFrame>,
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
        if !stop.load(Ordering::Relaxed) {
            log::info!("[{uid}] decoder stop flag set, exiting");
            break;
        }
        match nal_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(nal) => {
                nalu_count += 1;
                let Some(nal_data) = nal.get(4..) else {
                    continue;
                };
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
                        let w = frame.width as usize;
                        let h = frame.height as usize;
                        let chroma_len = (w / 2).checked_mul(h / 2);
                        if !valid_frame_dimensions(w, h)
                            || w % 2 != 0
                            || h % 2 != 0
                            || frame.y.len() < w.saturating_mul(h)
                            || chroma_len.is_none_or(|length| {
                                frame.u.len() < length || frame.v.len() < length
                            })
                        {
                            continue;
                        }
                        let rgba = yuv_to_rgba(&frame.y, &frame.u, &frame.v, w, h);
                        send_latest_frame(
                            &frame_tx,
                            &frame_rx,
                            RgbaFrame {
                                width: w,
                                height: h,
                                rgba,
                            },
                        );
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

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub fn decode_loop_openh264(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<RgbaFrame>,
    frame_rx: Receiver<RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
) -> bool {
    use openh264::{
        OpenH264API,
        decoder::{Decoder, DecoderConfig, Flush},
        formats::YUVSource,
    };

    let uid = sender_uid.to_owned();
    let mut decoder = match Decoder::with_api_config(
        OpenH264API::from_source(),
        DecoderConfig::new().flush_after_decode(Flush::NoFlush),
    ) {
        Ok(decoder) => decoder,
        Err(error) => {
            log::warn!("[{uid}] OpenH264 decoder initialization failed: {error}");
            return false;
        }
    };

    let start = Instant::now();
    let mut last_fps_log = start;
    let mut last_fps_count = 0_u64;
    let mut frame_count = 0_u64;
    let mut nalu_count = 0_u64;
    let mut error_count = 0_u64;
    log::info!("[{uid}] OpenH264 software decoder active");

    while stop.load(Ordering::Relaxed) {
        match nal_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(nal) => {
                nalu_count += 1;
                let Some(nal_data) = nal.get(4..) else {
                    continue;
                };
                if nal_data.is_empty() {
                    continue;
                }

                let mut packet = Vec::with_capacity(nal_data.len() + 4);
                packet.extend_from_slice(&[0, 0, 0, 1]);
                packet.extend_from_slice(nal_data);

                match decoder.decode(&packet) {
                    Ok(Some(frame)) => {
                        let (width, height) = frame.dimensions();
                        if !valid_frame_dimensions(width, height) {
                            continue;
                        }
                        let Some(rgba_len) = width
                            .checked_mul(height)
                            .and_then(|pixels| pixels.checked_mul(4))
                        else {
                            continue;
                        };
                        let mut rgba = vec![0; rgba_len];
                        frame.write_rgba8(&mut rgba);
                        send_latest_frame(
                            &frame_tx,
                            &frame_rx,
                            RgbaFrame {
                                width,
                                height,
                                rgba,
                            },
                        );
                        frame_count += 1;
                        let now = Instant::now();
                        let elapsed = now.duration_since(last_fps_log).as_secs_f64();
                        if elapsed >= 2.0 {
                            let fps = (frame_count - last_fps_count) as f64 / elapsed;
                            log::info!(
                                "[{uid}] OpenH264 decoded={frame_count} fps={fps:.1} nalus={nalu_count} errs={error_count} res={width}x{height}"
                            );
                            last_fps_log = now;
                            last_fps_count = frame_count;
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        error_count += 1;
                        if error_count <= 3 || error_count % 200 == 0 {
                            log::warn!(
                                "OpenH264 [{uid}] err=#{error_count} nalus=#{nalu_count}: {error}"
                            );
                        }
                    }
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                if frame_count == 0 && start.elapsed() >= Duration::from_secs(5) {
                    log::warn!("[{uid}] OpenH264 received no decodable frames; falling back");
                    return false;
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
    }

    let elapsed = start.elapsed().as_secs_f64().max(0.001);
    log::info!(
        "[{uid}] OpenH264 decoder stopped frames={frame_count} nalus={nalu_count} errors={error_count} avg_fps={:.1}",
        frame_count as f64 / elapsed
    );
    true
}

pub fn decode_loop(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<RgbaFrame>,
    frame_rx: Receiver<RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
) {
    log::info!("[{sender_uid}] decode_loop started");
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    if let Some(ffmpeg_info) = check_ffmpeg_hw() {
        log::info!(
            "[{sender_uid}] FFmpeg hwaccel available: {} at {:?}",
            ffmpeg_info.hwaccel,
            ffmpeg_info.path
        );
        if decode_loop_ffmpeg(
            nal_rx.clone(),
            frame_tx.clone(),
            frame_rx.clone(),
            sender_uid,
            stop.clone(),
            &ffmpeg_info,
        ) {
            return;
        }
        log::warn!("[{sender_uid}] FFmpeg decode failed, falling back");
    }
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    if decode_loop_openh264(
        nal_rx.clone(),
        frame_tx.clone(),
        frame_rx.clone(),
        sender_uid,
        stop.clone(),
    ) {
        return;
    }
    #[cfg(target_os = "android")]
    if decode_loop_android_hw(
        nal_rx.clone(),
        frame_tx.clone(),
        frame_rx.clone(),
        sender_uid,
        stop.clone(),
    ) {
        return;
    }
    log::info!("[{sender_uid}] using software decode");
    decode_loop_software(nal_rx, frame_tx, frame_rx, sender_uid, stop);
}

#[cfg(target_os = "android")]
fn decode_loop_android_hw(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<RgbaFrame>,
    frame_rx: Receiver<RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
) -> bool {
    use crate::camera::android::{
        hw_decoder_create, hw_decoder_pull, hw_decoder_push, hw_decoder_release,
    };
    use web_time::Duration;

    let uid = sender_uid.to_string();
    log::info!("[{uid}] trying Android MediaCodec decoder");
    let (width, height) = (640, 480);
    log::info!("[{uid}] creating MediaCodec decoder {width}x{height}");
    let mut handle = hw_decoder_create(width, height);
    if handle == 0 {
        log::warn!("[{uid}] MediaCodec decoder creation failed");
        return false;
    }

    let mut frame_count: u64 = 0;
    let start = Instant::now();
    let mut last_fps_log = start;
    let mut last_fps_count: u64 = 0;
    let mut last_frame_out = Instant::now();

    loop {
        if !stop.load(Ordering::Relaxed) {
            break;
        }
        let mut pushed = 0u64;
        loop {
            match nal_rx.try_recv() {
                Ok(nal) => {
                    let Some(data) = nal.get(4..) else {
                        continue;
                    };
                    if data.is_empty() {
                        continue;
                    }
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

        let mut got_frame = false;
        while let Some(rgba) = hw_decoder_pull(handle) {
            got_frame = true;
            last_frame_out = Instant::now();
            if rgba.len() < 8 {
                continue;
            }
            let w = u32::from_be_bytes([rgba[0], rgba[1], rgba[2], rgba[3]]) as usize;
            let h = u32::from_be_bytes([rgba[4], rgba[5], rgba[6], rgba[7]]) as usize;
            if !valid_frame_dimensions(w, h)
                || w.checked_mul(h).and_then(|pixels| pixels.checked_mul(4)) != Some(rgba.len() - 8)
            {
                continue;
            }
            let frame_data = rgba[8..].to_vec();
            send_latest_frame(
                &frame_tx,
                &frame_rx,
                RgbaFrame {
                    width: w,
                    height: h,
                    rgba: frame_data,
                },
            );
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

        if pushed > 0 && !got_frame && last_frame_out.elapsed() > Duration::from_secs(3) {
            log::warn!("[{uid}] decoder stalled (pushed NALs, no output), recreating...");
            hw_decoder_release(handle);
            handle = hw_decoder_create(width, height);
            if handle == 0 {
                log::error!("[{uid}] decoder recreation failed");
                break;
            }
            last_frame_out = Instant::now();
            log::info!("[{uid}] decoder recreated");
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

fn yuv_to_rgba(y: &[u8], u: &[u8], v: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; width * height * 4];
    for row in 0..height {
        for col in 0..width {
            let yi = row * width + col;
            let ui = (row / 2) * (width / 2) + (col / 2);
            let vi = ui;
            let y_val = y[yi] as f32;
            let u_val = u[ui] as f32 - 128.0;
            let v_val = v[vi] as f32 - 128.0;
            let r = (y_val + 1.402 * v_val).clamp(0.0, 255.0) as u8;
            let g = (y_val - 0.344 * u_val - 0.714 * v_val).clamp(0.0, 255.0) as u8;
            let b = (y_val + 1.772 * u_val).clamp(0.0, 255.0) as u8;
            let off = yi * 4;
            rgba[off] = r;
            rgba[off + 1] = g;
            rgba[off + 2] = b;
            rgba[off + 3] = 255;
        }
    }
    rgba
}
