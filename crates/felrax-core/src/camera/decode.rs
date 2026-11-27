//! Decode handling for Felrax core camera.

use crate::camera::{RgbaFrame, VideoCodec};
use crossbeam_channel::{Receiver, Sender};
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use std::sync::{Mutex, OnceLock};
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use web_time::Duration;
use web_time::Instant;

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
    pub decoder: &'static str,
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub fn check_ffmpeg(codec: VideoCodec) -> Option<FfmpegInfo> {
    static CACHE: OnceLock<Mutex<HashMap<i32, Option<FfmpegInfo>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(cache) = cache.lock()
        && let Some(result) = cache.get(&(codec as i32))
    {
        return result.clone();
    }

    let result = detect_ffmpeg(codec);
    if let Ok(mut cache) = cache.lock() {
        cache.insert(codec as i32, result.clone());
    }
    result
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn detect_ffmpeg(codec: VideoCodec) -> Option<FfmpegInfo> {
    use std::process::Command;

    (|| {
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
        let decoders = Command::new(&path)
            .args(["-hide_banner", "-decoders"])
            .output()
            .ok()?;
        if !decoders.status.success() {
            return None;
        }

        let decoder_list = String::from_utf8_lossy(&decoders.stdout);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let available = stdout.lines().map(str::trim).collect::<Vec<_>>();
        let priority: &[&str] = if cfg!(target_os = "windows") {
            &["d3d11va", "d3d12va", "dxva2", "cuda", "qsv"]
        } else if std::path::Path::new("/dev/nvidia0").exists() {
            &["cuda", "vaapi", "qsv"]
        } else {
            &["vaapi", "qsv", "cuda"]
        };
        let hwaccel = priority.iter().copied().find(|candidate| {
            available.contains(candidate)
                && decoder_list.lines().any(|line| {
                    let name = line.split_whitespace().nth(1).unwrap_or_default();
                    match (*candidate, codec) {
                        ("cuda", VideoCodec::Av1) => name == "av1_cuvid",
                        ("cuda", VideoCodec::H264) => name == "h264_cuvid" || name == "h264",
                        ("cuda", VideoCodec::Vp8) => name == "vp8_cuvid",
                        ("qsv", VideoCodec::Av1) => name == "av1_qsv" || name == "av1",
                        ("qsv", VideoCodec::H264) => name == "h264_qsv" || name == "h264",
                        ("qsv", VideoCodec::Vp8) => name == "vp8_qsv",
                        (_, VideoCodec::Av1) => name == "av1",
                        (_, VideoCodec::H264) => name == "h264",
                        (_, VideoCodec::Vp8) => false,
                    }
                })
        });
        let Some(hwaccel) = hwaccel else {
            if codec.is_vp8()
                && decoder_list
                    .lines()
                    .any(|line| line.split_whitespace().nth(1) == Some("vp8"))
            {
                return Some(FfmpegInfo {
                    path,
                    hwaccel: "none",
                    decoder: "vp8",
                });
            }
            return None;
        };
        let decoder = match (hwaccel, codec) {
            ("cuda", VideoCodec::Av1) if decoder_list.contains("av1_cuvid") => "av1_cuvid",
            ("cuda", VideoCodec::H264) if decoder_list.contains("h264_cuvid") => "h264_cuvid",
            ("cuda", VideoCodec::Vp8) if decoder_list.contains("vp8_cuvid") => "vp8_cuvid",
            ("qsv", VideoCodec::Av1) if decoder_list.contains("av1_qsv") => "av1_qsv",
            ("qsv", VideoCodec::H264) if decoder_list.contains("h264_qsv") => "h264_qsv",
            ("qsv", VideoCodec::Vp8) if decoder_list.contains("vp8_qsv") => "vp8_qsv",
            (_, VideoCodec::Av1) => "av1",
            (_, VideoCodec::H264) => "h264",
            (_, VideoCodec::Vp8) => "vp8",
        };
        log::info!("FFmpeg hardware decoder backend available: {hwaccel}");
        Some(FfmpegInfo {
            path,
            hwaccel,
            decoder,
        })
    })()
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub fn check_ffmpeg_hw(codec: VideoCodec) -> Option<FfmpegInfo> {
    check_ffmpeg(codec).filter(|info| info.hwaccel != "none")
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub fn decode_loop_ffmpeg(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<RgbaFrame>,
    frame_rx: Receiver<RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
    ffmpeg_info: &FfmpegInfo,
    codec: VideoCodec,
) -> Result<(), String> {
    use ffmpeg_sidecar::child::FfmpegChild;
    use ffmpeg_sidecar::command::FfmpegCommand;
    use ffmpeg_sidecar::event::{FfmpegEvent, OutputVideoFrame};
    use std::io::Write;
    let uid = sender_uid.to_string();
    let hwaccel = ffmpeg_info.hwaccel;
    let hardware_accelerated = hwaccel != "none";

    if hardware_accelerated {
        log::info!(
            "[{uid}] starting hardware-accelerated FFmpeg decode with {hwaccel} path={:?}",
            ffmpeg_info.path
        );
    } else {
        log::info!(
            "[{uid}] starting FFmpeg software decode path={:?}",
            ffmpeg_info.path
        );
    }

    let mut cmd = FfmpegCommand::new_with_path(&ffmpeg_info.path);
    if hardware_accelerated {
        cmd.hwaccel(hwaccel);
    }
    let output_format = match hwaccel {
        "cuda" => "cuda",
        "vaapi" => "vaapi",
        "qsv" => "qsv",
        "d3d11va" => "d3d11",
        "d3d12va" => "d3d12",
        "dxva2" => "dxva2_vld",
        "none" => "",
        _ => {
            log::error!("[{uid}] unsupported hardware decoder output {hwaccel}");
            return Err(format!(
                "Unsupported hardware decoder output format: {hwaccel}"
            ));
        }
    };
    if hardware_accelerated {
        if hwaccel == "cuda" {
            cmd.args(["-hwaccel_output_format", "cuda"]);
        } else {
            cmd.args(["-hwaccel_output_format", output_format]);
        }
    }
    let input_format = if codec.is_av1() {
        "obu"
    } else if codec.is_vp8() {
        "ivf"
    } else {
        "h264"
    };
    cmd.args(["-c:v", ffmpeg_info.decoder])
        .format(input_format)
        .input("pipe:0");
    if hardware_accelerated {
        cmd.args([
            "-vf",
            "hwdownload,format=nv12,format=rgba",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ]);
    } else {
        cmd.args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    }
    let mut ffmpeg: FfmpegChild = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            log::warn!("[{uid}] FFmpeg spawn failed: {e}");
            return Err(format!("Unable to start FFmpeg hardware decoder: {e}"));
        }
    };
    let mut stdin = match ffmpeg.take_stdin() {
        Some(s) => s,
        None => {
            log::warn!("[{uid}] FFmpeg stdin not available");
            return Err("FFmpeg hardware decoder stdin is unavailable.".to_owned());
        }
    };

    let nal_rx_clone = nal_rx.clone();
    let stop_clone = stop.clone();
    let feeder_active = Arc::new(AtomicBool::new(true));
    let feeder_active_clone = feeder_active.clone();
    let uid_clone = uid.clone();

    let feeder = std::thread::spawn(move || {
        let mut total_written: u64 = 0;
        let mut nal_count: u64 = 0;
        let mut vp8_ivf = super::vp8::IvfStream::default();
        loop {
            if !stop_clone.load(Ordering::Relaxed) || !feeder_active_clone.load(Ordering::Acquire) {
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
                    if nal_count.is_multiple_of(100) {
                        log::debug!(
                            "[{uid_clone}] FFmpeg feeder: {nal_count} NALs, {total_written} bytes"
                        );
                    }
                    let Some(unit) = nal.get(4..) else {
                        continue;
                    };
                    if unit.is_empty() {
                        continue;
                    }
                    let write_result = if codec.is_vp8() {
                        match vp8_ivf.write_frame(super::vp8::Vp8Frame::new(unit), &mut stdin) {
                            Ok(true) => Ok(()),
                            Ok(false) => continue,
                            Err(error) => Err(error),
                        }
                    } else if codec.is_av1() {
                        stdin.write_all(unit)
                    } else {
                        stdin
                            .write_all(&[0, 0, 0, 1])
                            .and_then(|()| stdin.write_all(unit))
                    };
                    if write_result.is_err() {
                        break;
                    }
                    total_written += unit.len() as u64;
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
            feeder_active.store(false, Ordering::Release);
            let _ = feeder.join();
            return Err(format!("Unable to read FFmpeg decoder output: {error}"));
        }
    };

    let mut last_ffmpeg_error = None;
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
                last_ffmpeg_error = Some(e.to_string());
            }
            _ => {}
        }
    }

    feeder_active.store(false, Ordering::Release);
    let _ = feeder.join();
    let total_s = start.elapsed().as_secs_f64();
    log::info!(
        "[{uid}] FFmpeg decode ended, frames={frame_count} avg_fps={:.1} hw={hwaccel}",
        frame_count as f64 / total_s.max(0.001)
    );
    if stop.load(Ordering::Relaxed) {
        Err(last_ffmpeg_error.unwrap_or_else(|| {
            format!("FFmpeg hardware decoder ({hwaccel}) stopped unexpectedly.")
        }))
    } else {
        Ok(())
    }
}

pub fn decode_loop(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<RgbaFrame>,
    frame_rx: Receiver<RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
    codec: VideoCodec,
) -> Result<(), String> {
    if !codec.is_enabled() {
        return Err(format!(
            "{} is disabled in this build; enable the Cargo feature codec-{}",
            codec.label(),
            match codec {
                VideoCodec::Av1 => "av1",
                VideoCodec::Vp8 => "vp8",
                VideoCodec::H264 => "h264",
            }
        ));
    }

    log::info!("[{sender_uid}] decode_loop started");
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    {
        let ffmpeg_info = if codec.is_vp8() {
            check_ffmpeg(codec)
        } else {
            check_ffmpeg_hw(codec)
        }
        .ok_or_else(|| {
            if codec.is_vp8() {
                "FFmpeg with VP8 decoding support is unavailable.".to_owned()
            } else {
                format!("Hardware {} decoding is unavailable. Install FFmpeg with matching GPU decoding support and ensure that a supported driver is active.", codec.label())
            }
        })?;
        decode_loop_ffmpeg(
            nal_rx,
            frame_tx,
            frame_rx,
            sender_uid,
            stop.clone(),
            &ffmpeg_info,
            codec,
        )
        .map_err(|error| format!("{} decoding failed: {error}", codec.label()))
    }
    #[cfg(target_os = "android")]
    {
        if decode_loop_android_hw(nal_rx, frame_tx, frame_rx, sender_uid, stop.clone(), codec) {
            return Ok(());
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        Err(format!(
            "This device has no working {} decoder.",
            codec.label()
        ))
    }
    #[cfg(not(any(
        target_os = "windows",
        target_os = "linux",
        target_os = "macos",
        target_os = "android"
    )))]
    {
        let _ = (nal_rx, frame_tx, frame_rx, stop, codec);
        Err(format!(
            "Hardware {} decoding is not supported on this platform.",
            codec.label()
        ))
    }
}

#[cfg(target_os = "android")]
fn decode_loop_android_hw(
    nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
    frame_tx: Sender<RgbaFrame>,
    frame_rx: Receiver<RgbaFrame>,
    sender_uid: &str,
    stop: Arc<AtomicBool>,
    codec: VideoCodec,
) -> bool {
    use crate::camera::android::{
        hw_decoder_create, hw_decoder_failed, hw_decoder_mark_failed, hw_decoder_pull,
        hw_decoder_push, hw_decoder_release,
    };
    use web_time::Duration;

    let uid = sender_uid.to_string();
    log::info!("[{uid}] trying Android MediaCodec decoder");
    let (width, height) = (640, 480);
    log::info!("[{uid}] creating MediaCodec decoder {width}x{height}");
    let mut handle = hw_decoder_create(width, height, codec);
    if handle == 0 {
        log::warn!("[{uid}] MediaCodec decoder creation failed");
        return false;
    }

    let mut frame_count: u64 = 0;
    let start = Instant::now();
    let mut last_fps_log = start;
    let mut last_fps_count: u64 = 0;
    let mut decoder_progress_at: Option<Instant> = None;
    let mut last_input_at: Option<Instant> = None;
    let mut last_failure_check = Instant::now();
    let mut stalled_recreations = 0_u8;
    let mut waiting_for_keyframe = true;
    let mut h264_sps = None;
    let mut h264_pps = None;

    loop {
        if !stop.load(Ordering::Relaxed) {
            break;
        }
        let mut pushed = 0u64;
        let mut received = 0u64;
        loop {
            match nal_rx.try_recv() {
                Ok(unit) => {
                    let Some(data) = unit.get(4..) else {
                        continue;
                    };
                    if data.is_empty() {
                        continue;
                    }
                    received += 1;

                    if codec.is_av1() {
                        if waiting_for_keyframe && super::av1::SequenceHeader::find(data).is_none()
                        {
                            continue;
                        }
                        waiting_for_keyframe = false;
                    } else if codec.is_vp8() {
                        if waiting_for_keyframe && !super::vp8::Vp8Frame::new(data).is_keyframe() {
                            continue;
                        }
                        waiting_for_keyframe = false;
                    } else {
                        let Some(nal_type) = data.first().map(|byte| byte & 0x1f) else {
                            continue;
                        };
                        match nal_type {
                            7 => h264_sps = Some(data.to_vec()),
                            8 => h264_pps = Some(data.to_vec()),
                            _ => {}
                        }
                        if waiting_for_keyframe {
                            if nal_type != 5 {
                                continue;
                            }
                            for config in [h264_sps.as_deref(), h264_pps.as_deref()]
                                .into_iter()
                                .flatten()
                            {
                                let mut packet = Vec::with_capacity(4 + config.len());
                                packet.extend_from_slice(&[0, 0, 0, 1]);
                                packet.extend_from_slice(config);
                                if hw_decoder_push(handle, &packet) {
                                    pushed += 1;
                                }
                            }
                            waiting_for_keyframe = false;
                        }
                    }

                    let input_at = Instant::now();
                    let input_resumed = last_input_at
                        .is_none_or(|last_input| last_input.elapsed() >= Duration::from_secs(1));
                    if input_resumed {
                        decoder_progress_at = Some(input_at);
                    }
                    last_input_at = Some(input_at);
                    let mut h264_packet = Vec::new();
                    let decoder_data = if codec.is_av1() || codec.is_vp8() {
                        data
                    } else {
                        h264_packet.reserve(4 + data.len());
                        h264_packet.extend_from_slice(&[0, 0, 0, 1]);
                        h264_packet.extend_from_slice(data);
                        &h264_packet
                    };
                    if hw_decoder_push(handle, decoder_data) {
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
            stalled_recreations = 0;
            decoder_progress_at = Some(Instant::now());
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

        let input_is_active =
            last_input_at.is_some_and(|last_input| last_input.elapsed() < Duration::from_secs(1));
        let decoder_failed = input_is_active
            && !got_frame
            && last_failure_check.elapsed() >= Duration::from_millis(100)
            && {
                last_failure_check = Instant::now();
                hw_decoder_failed(handle)
            };
        let watchdog_stalled = input_is_active
            && !got_frame
            && decoder_progress_at
                .is_some_and(|last_progress| last_progress.elapsed() > Duration::from_secs(3));
        if decoder_failed || watchdog_stalled {
            stalled_recreations = stalled_recreations.saturating_add(1);
            if stalled_recreations > 1 {
                log::error!("[{uid}] MediaCodec decoder repeatedly failed to produce frames");
                hw_decoder_release(handle);
                return false;
            }
            if watchdog_stalled && !decoder_failed {
                hw_decoder_mark_failed(handle);
            }
            let failure = if decoder_failed {
                "reported a codec error"
            } else {
                "stalled without producing frames"
            };
            log::warn!(
                "[{uid}] MediaCodec {} decoder {failure} (received {received} encoded units, queued {pushed}); trying the next codec...",
                codec.label()
            );
            hw_decoder_release(handle);
            handle = hw_decoder_create(width, height, codec);
            if handle == 0 {
                log::error!("[{uid}] decoder recreation failed");
                return false;
            }
            decoder_progress_at = None;
            last_input_at = None;
            last_failure_check = Instant::now();
            waiting_for_keyframe = true;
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
