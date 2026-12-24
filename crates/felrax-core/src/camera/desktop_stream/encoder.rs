use super::super::av1::{SequenceHeader, TemporalUnit, TemporalUnitBuffer};
use crate::camera::{RgbaFrame, VideoCodec};
use crossbeam_channel::{Sender, bounded};
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
struct EncoderSpec {
    name: &'static str,
    vaapi_device: Option<PathBuf>,
}

pub(super) struct FfmpegEncoder {
    pub(super) frame_tx: Sender<RgbaFrame>,
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Child>>,
    workers: Vec<JoinHandle<()>>,
}

pub(super) struct EncoderConfig {
    pub(super) input_width: u32,
    pub(super) input_height: u32,
    pub(super) output_width: u32,
    pub(super) output_height: u32,
    pub(super) fps: u32,
    pub(super) bitrate: u32,
    pub(super) iframe_interval: u32,
    pub(super) codec: VideoCodec,
}

impl FfmpegEncoder {
    pub(super) fn start(config: EncoderConfig, nal_tx: Sender<Vec<u8>>) -> Result<Self, String> {
        let EncoderConfig {
            input_width,
            input_height,
            output_width,
            output_height,
            fps,
            bitrate,
            iframe_interval,
            codec,
        } = config;
        let path = find_ffmpeg().ok_or_else(|| {
            "Desktop camera sending requires FFmpeg. Install FFmpeg and ensure it is on PATH, then restart Felrax.".to_owned()
        })?;
        let spec = select_encoder(&path, codec, output_width, output_height, bitrate, fps)?;
        let mut command = Command::new(&path);
        command
            .args(["-hide_banner", "-loglevel", "warning", "-nostdin", "-y"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(device) = &spec.vaapi_device {
            command.arg("-vaapi_device").arg(device);
        }
        let input_size = format!("{input_width}x{input_height}");
        command.args([
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
            "-video_size",
            &input_size,
            "-framerate",
            &fps.max(1).to_string(),
            "-i",
            "pipe:0",
            "-an",
        ]);
        if spec.vaapi_device.is_some() {
            command.args([
                "-vf",
                &format!("scale={output_width}:{output_height},format=nv12,hwupload"),
            ]);
        } else {
            command.args([
                "-vf",
                &format!("scale={output_width}:{output_height},format=yuv420p"),
            ]);
        }
        let gop = fps.max(1).saturating_mul(iframe_interval.clamp(1, 5));
        command.args(["-c:v", spec.name]);
        if spec.name == "h264_videotoolbox" {
            command.args(["-allow_sw", "0"]);
        }
        if spec.name == "libvpx" {
            command.args([
                "-deadline",
                "realtime",
                "-cpu-used",
                "8",
                "-lag-in-frames",
                "0",
                "-auto-alt-ref",
                "0",
            ]);
        }
        if !codec.is_av1() && !codec.is_vp8() {
            command.args(["-profile:v", encoder_profile(spec.name)]);
        }
        command
            .args(["-bf", "0"])
            .args(["-b:v", &bitrate.max(250_000).to_string()])
            .args(["-maxrate", &bitrate.max(250_000).to_string()])
            .args([
                "-bufsize",
                &bitrate.max(250_000).saturating_mul(2).to_string(),
            ])
            .args(["-g", &gop.to_string()]);
        let output_format = if codec.is_av1() {
            "obu"
        } else if codec.is_vp8() {
            "ivf"
        } else {
            "h264"
        };
        command.args(["-f", output_format, "pipe:1"]);
        let mut child = command.spawn().map_err(|error| {
            format!("Unable to start FFmpeg {} encoder: {error}", codec.label())
        })?;
        let Some(stdin) = child.stdin.take() else {
            terminate_child(&mut child);
            return Err("FFmpeg encoder stdin is unavailable".to_owned());
        };
        let Some(stdout) = child.stdout.take() else {
            terminate_child(&mut child);
            return Err("FFmpeg encoder stdout is unavailable".to_owned());
        };
        let Some(stderr) = child.stderr.take() else {
            terminate_child(&mut child);
            return Err("FFmpeg encoder stderr is unavailable".to_owned());
        };
        let child = Arc::new(Mutex::new(child));
        let stop = Arc::new(AtomicBool::new(false));
        let (frame_tx, frame_rx) = bounded::<RgbaFrame>(2);
        let feeder_stop = stop.clone();
        let feeder = thread::Builder::new()
            .name("felrax-camera-encoder-input".to_owned())
            .spawn(move || {
                let mut stdin = stdin;
                while !feeder_stop.load(Ordering::Acquire) {
                    match frame_rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(frame) => {
                            if stdin.write_all(&frame.rgba).is_err() {
                                break;
                            }
                        }
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                        Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        let feeder = match feeder {
            Ok(worker) => worker,
            Err(error) => {
                stop.store(true, Ordering::Release);
                terminate_shared_child(&child);
                return Err(format!(
                    "Unable to start FFmpeg camera input worker: {error}"
                ));
            }
        };
        let output_stop = stop.clone();
        let output_codec = codec;
        let output = thread::Builder::new()
            .name("felrax-camera-encoder-output".to_owned())
            .spawn(move || {
                if output_codec.is_av1() {
                    read_av1_obus(stdout, nal_tx, output_stop)
                } else if output_codec.is_vp8() {
                    read_vp8_ivf_frames(stdout, nal_tx, output_stop)
                } else {
                    read_annex_b(stdout, nal_tx, output_stop)
                }
            });
        let output = match output {
            Ok(worker) => worker,
            Err(error) => {
                stop.store(true, Ordering::Release);
                terminate_shared_child(&child);
                let _ = feeder.join();
                return Err(format!(
                    "Unable to start FFmpeg camera output worker: {error}"
                ));
            }
        };
        let stderr_stop = stop.clone();
        let stderr_worker = thread::Builder::new()
            .name("felrax-camera-encoder-log".to_owned())
            .spawn(move || {
                let mut reader = std::io::BufReader::new(stderr);
                let mut line = String::new();
                while !stderr_stop.load(Ordering::Acquire) {
                    line.clear();
                    match std::io::BufRead::read_line(&mut reader, &mut line) {
                        Ok(0) => break,
                        Ok(_) => log::warn!("Desktop FFmpeg camera encoder: {}", line.trim()),
                        Err(_) => break,
                    }
                }
            });
        let stderr_worker = match stderr_worker {
            Ok(worker) => worker,
            Err(error) => {
                stop.store(true, Ordering::Release);
                terminate_shared_child(&child);
                let _ = feeder.join();
                let _ = output.join();
                return Err(format!("Unable to start FFmpeg camera log worker: {error}"));
            }
        };
        log::info!(
            "Desktop camera {} encoder started encoder={} input={}x{} output={}x{} fps={} bitrate={}",
            codec.label(),
            spec.name,
            input_width,
            input_height,
            output_width,
            output_height,
            fps,
            bitrate
        );
        Ok(Self {
            frame_tx,
            stop,
            child,
            workers: vec![feeder, output, stderr_worker],
        })
    }

    pub(super) fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }

    pub(super) fn failure(&self) -> Option<String> {
        if self.stop.load(Ordering::Acquire) {
            return None;
        }
        let mut child = self.child.lock().ok()?;
        match child.try_wait() {
            Ok(Some(status)) => Some(format!(
                "Desktop FFmpeg camera encoder exited unexpectedly with {status}."
            )),
            Ok(None) => None,
            Err(error) => Some(format!("Unable to check desktop FFmpeg encoder: {error}")),
        }
    }
}

impl Drop for FfmpegEncoder {
    fn drop(&mut self) {
        self.stop();
    }
}

fn terminate_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn terminate_shared_child(child: &Arc<Mutex<Child>>) {
    if let Ok(mut child) = child.lock() {
        terminate_child(&mut child);
    }
}

fn select_encoder(
    ffmpeg: &PathBuf,
    codec: VideoCodec,
    width: u32,
    height: u32,
    bitrate: u32,
    fps: u32,
) -> Result<EncoderSpec, String> {
    let output = Command::new(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
        .map_err(|error| format!("Unable to inspect FFmpeg encoders: {error}"))?;
    let encoders = String::from_utf8_lossy(&output.stdout);
    let mut candidates = Vec::new();
    #[cfg(target_os = "linux")]
    {
        let vaapi_encoder = if codec.is_av1() {
            "av1_vaapi"
        } else if codec.is_vp8() {
            "vp8_vaapi"
        } else {
            "h264_vaapi"
        };
        if let Some(device) = ["/dev/dri/renderD128", "/dev/dri/renderD129"]
            .iter()
            .map(PathBuf::from)
            .find(|device| device.exists())
            && encoders.contains(vaapi_encoder)
        {
            candidates.push(EncoderSpec {
                name: vaapi_encoder,
                vaapi_device: Some(device),
            });
        }
    }
    #[cfg(target_os = "windows")]
    let hardware_encoders = if codec.is_vp8() {
        ["", "", ""]
    } else if codec.is_av1() {
        ["av1_nvenc", "av1_qsv", "av1_amf"]
    } else {
        ["h264_nvenc", "h264_qsv", "h264_amf"]
    };
    #[cfg(target_os = "linux")]
    let hardware_encoders = if codec.is_vp8() {
        ["", "", ""]
    } else if codec.is_av1() {
        ["av1_nvenc", "av1_qsv", "av1_vaapi"]
    } else {
        ["h264_nvenc", "h264_qsv", ""]
    };
    #[cfg(target_os = "macos")]
    let hardware_encoders = if codec.is_vp8() {
        ["", "", ""]
    } else if codec.is_av1() {
        ["", "", ""]
    } else {
        ["h264_videotoolbox", "", ""]
    };
    for name in hardware_encoders {
        if name.is_empty() {
            continue;
        }
        if encoders.contains(name) {
            candidates.push(EncoderSpec {
                name,
                vaapi_device: None,
            });
        }
    }
    if codec.is_vp8() && encoders.contains("libvpx") {
        candidates.push(EncoderSpec {
            name: "libvpx",
            vaapi_device: None,
        });
    }
    for candidate in candidates {
        let mut probe = Command::new(ffmpeg);
        probe.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
        if let Some(device) = &candidate.vaapi_device {
            probe.arg("-vaapi_device").arg(device);
        }
        probe.args([
            "-f",
            "lavfi",
            "-i",
            &format!("color=c=black:s={width}x{height}:r={}", fps.max(1)),
            "-frames:v",
            "1",
        ]);
        if candidate.vaapi_device.is_some() {
            probe.args(["-vf", "format=nv12,hwupload"]);
        }
        probe.args(["-c:v", candidate.name]);
        if candidate.name == "h264_videotoolbox" {
            probe.args(["-allow_sw", "0"]);
        }
        if !codec.is_av1() && !codec.is_vp8() {
            probe.args(["-profile:v", encoder_profile(candidate.name)]);
        }
        if candidate.name == "libvpx" {
            probe.args([
                "-deadline",
                "realtime",
                "-cpu-used",
                "8",
                "-lag-in-frames",
                "0",
                "-auto-alt-ref",
                "0",
            ]);
        }
        let status = probe
            .args(["-b:v", &bitrate.max(250_000).to_string(), "-f", "null", "-"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_ok_and(|status| status.success()) {
            return Ok(candidate);
        }
    }
    if codec.is_av1() {
        Err("No working hardware AV1 encoder was found. This GPU or FFmpeg build may not support AV1 encoding.".to_owned())
    } else if codec.is_vp8() {
        Err("No working VP8 encoder was found. Install FFmpeg with libvpx support or a VP8 hardware encoder.".to_owned())
    } else {
        Err("No working hardware H.264 encoder was found. Install FFmpeg with GPU encoder support (VAAPI, NVENC, QSV, AMF, or VideoToolbox) and ensure the GPU driver is available.".to_owned())
    }
}

fn encoder_profile(encoder: &str) -> &'static str {
    if encoder == "h264_vaapi" {
        "constrained_baseline"
    } else {
        "baseline"
    }
}

fn find_ffmpeg() -> Option<PathBuf> {
    let adjacent = std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.parent().map(|parent| {
                parent.join(if cfg!(target_os = "windows") {
                    "ffmpeg.exe"
                } else {
                    "ffmpeg"
                })
            })
        })
        .filter(|path| path.is_file());
    adjacent.or_else(|| {
        let candidates: &[&str] = if cfg!(target_os = "linux") {
            &["/usr/bin/ffmpeg", "/usr/local/bin/ffmpeg"]
        } else if cfg!(target_os = "windows") {
            &["C:\\ffmpeg\\bin\\ffmpeg.exe"]
        } else {
            &[]
        };
        candidates
            .iter()
            .map(PathBuf::from)
            .find(|path| path.is_file())
            .or_else(|| {
                Command::new(if cfg!(target_os = "windows") {
                    "ffmpeg.exe"
                } else {
                    "ffmpeg"
                })
                .arg("-version")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .ok()
                .filter(|status| status.success())
                .map(|_| {
                    PathBuf::from(if cfg!(target_os = "windows") {
                        "ffmpeg.exe"
                    } else {
                        "ffmpeg"
                    })
                })
            })
    })
}

fn read_annex_b(mut stdout: impl Read, nal_tx: Sender<Vec<u8>>, stop: Arc<AtomicBool>) {
    let mut buffer = Vec::with_capacity(64 * 1024);
    let mut chunk = [0u8; 32 * 1024];
    while !stop.load(Ordering::Acquire) {
        let read = match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                log::warn!("Desktop FFmpeg camera output failed: {error}");
                break;
            }
        };
        buffer.extend_from_slice(&chunk[..read]);
        while let Some(nal) = take_annex_b_nal(&mut buffer, false) {
            let _ = nal_tx.try_send(nal);
        }
        if buffer.len() > 2 * 1024 * 1024 {
            log::warn!("Desktop FFmpeg camera NAL buffer exceeded limit");
            buffer.clear();
        }
    }
    while let Some(nal) = take_annex_b_nal(&mut buffer, true) {
        let _ = nal_tx.try_send(nal);
    }
}

fn read_av1_obus(mut stdout: impl Read, unit_tx: Sender<Vec<u8>>, stop: Arc<AtomicBool>) {
    let mut buffer = TemporalUnitBuffer::default();
    let mut chunk = [0u8; 32 * 1024];
    let mut sequence_header = None;
    while !stop.load(Ordering::Acquire) {
        let read = match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                log::warn!("Desktop FFmpeg AV1 output failed: {error}");
                break;
            }
        };
        buffer.push(&chunk[..read]);
        while let Some(unit) = buffer.take(false) {
            if !unit.is_empty() {
                if let Some(header) = SequenceHeader::find(&unit) {
                    sequence_header = Some(header);
                }
                let unit = TemporalUnit::normalize(&unit, sequence_header.as_ref());
                let _ = unit_tx.try_send(unit);
            }
        }
        if buffer.exceeds_limit() {
            log::warn!("Desktop FFmpeg AV1 temporal unit buffer exceeded limit");
            buffer.clear();
        }
    }
    if let Some(unit) = buffer.take(true)
        && !unit.is_empty()
    {
        if let Some(header) = SequenceHeader::find(&unit) {
            sequence_header = Some(header);
        }
        let unit = TemporalUnit::normalize(&unit, sequence_header.as_ref());
        let _ = unit_tx.try_send(unit);
    }
}

fn read_vp8_ivf_frames(mut stdout: impl Read, unit_tx: Sender<Vec<u8>>, stop: Arc<AtomicBool>) {
    let mut buffer = Vec::with_capacity(64 * 1024);
    let mut chunk = [0u8; 32 * 1024];
    let mut header_read = false;
    while !stop.load(Ordering::Acquire) {
        let read = match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                log::warn!("Desktop FFmpeg VP8 output failed: {error}");
                break;
            }
        };
        buffer.extend_from_slice(&chunk[..read]);
        if !header_read {
            if buffer.len() < 32 {
                continue;
            }
            if &buffer[..4] != b"DKIF" || &buffer[8..12] != b"VP80" {
                log::warn!("Desktop FFmpeg emitted an invalid VP8 IVF header");
                return;
            }
            buffer.drain(..32);
            header_read = true;
        }
        loop {
            if buffer.len() < 12 {
                break;
            }
            let frame_size =
                u32::from_le_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
            if frame_size == 0 || frame_size > 1024 * 1024 {
                log::warn!("Desktop FFmpeg emitted an invalid VP8 frame size: {frame_size}");
                return;
            }
            let Some(packet_size) = 12usize.checked_add(frame_size) else {
                return;
            };
            if buffer.len() < packet_size {
                break;
            }
            let frame = buffer[12..packet_size].to_vec();
            buffer.drain(..packet_size);
            let _ = unit_tx.try_send(frame);
        }
        if buffer.len() > 2 * 1024 * 1024 {
            log::warn!("Desktop FFmpeg VP8 frame buffer exceeded limit");
            buffer.clear();
            header_read = false;
        }
    }
}

fn take_annex_b_nal(buffer: &mut Vec<u8>, eof: bool) -> Option<Vec<u8>> {
    let (first, first_len) = find_start_code(buffer, 0)?;
    let (next, _) = match find_start_code(buffer, first + first_len) {
        Some(next) => next,
        None if eof => (buffer.len(), 0),
        None => return None,
    };
    let mut start = first + first_len;
    let mut end = next;
    while start < end && buffer[start] == 0 {
        start += 1;
    }
    while end > start && buffer[end - 1] == 0 {
        end -= 1;
    }
    let nal = if start < end {
        Some(buffer[start..end].to_vec())
    } else {
        None
    };
    buffer.drain(..next);
    nal
}

fn find_start_code(bytes: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut index = from;
    while index + 3 <= bytes.len() {
        if index + 4 <= bytes.len() && bytes[index..index + 4] == [0, 0, 0, 1] {
            return Some((index, 4));
        }
        if bytes[index..index + 3] == [0, 0, 1] {
            return Some((index, 3));
        }
        index += 1;
    }
    None
}
