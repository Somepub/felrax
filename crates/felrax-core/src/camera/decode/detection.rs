#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use super::FfmpegInfo;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use crate::camera::VideoCodec;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};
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
        let generic_decoder = match codec {
            VideoCodec::Av1 => "av1",
            VideoCodec::H264 => "h264",
            VideoCodec::Vp8 => "vp8",
        };
        let generic_decoder_available = decoder_list
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(generic_decoder));
        let decoder_arg = format!("decoder={generic_decoder}");
        let supported_hwaccels = Command::new(&path)
            .args(["-hide_banner", "-h", decoder_arg.as_str()])
            .output()
            .ok()
            .map(|output| {
                let help = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                help.lines()
                    .find_map(|line| line.trim().strip_prefix("Supported hardware devices:"))
                    .map(|devices| {
                        devices
                            .split_whitespace()
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            })
            .unwrap_or_default();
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
            let specific_decoder_available = match (*candidate, codec) {
                ("cuda", VideoCodec::Av1) => decoder_list.contains("av1_cuvid"),
                ("cuda", VideoCodec::H264) => decoder_list.contains("h264_cuvid"),
                ("cuda", VideoCodec::Vp8) => decoder_list.contains("vp8_cuvid"),
                ("qsv", VideoCodec::Av1) => decoder_list.contains("av1_qsv"),
                ("qsv", VideoCodec::H264) => decoder_list.contains("h264_qsv"),
                ("qsv", VideoCodec::Vp8) => decoder_list.contains("vp8_qsv"),
                _ => false,
            };
            let generic_decoder_available = generic_decoder_available
                && supported_hwaccels
                    .iter()
                    .any(|supported| supported == *candidate);
            available.contains(candidate)
                && (specific_decoder_available || generic_decoder_available)
                && hardware_device_is_usable(&path, candidate)
        });
        let Some(hwaccel) = hwaccel else {
            if codec.is_vp8()
                && !gpu_device_present()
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
        log::info!("FFmpeg hardware decoder backend selected: {hwaccel}");
        Some(FfmpegInfo {
            path,
            hwaccel,
            decoder,
        })
    })()
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(super) fn gpu_device_present() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::path::Path::new("/dev/nvidia0").exists()
            || std::fs::read_dir("/dev/dri").is_ok_and(|entries| {
                entries.flatten().any(|entry| {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    name.starts_with("card") || name.starts_with("renderD")
                })
            })
    }
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND, IDXGIFactory1,
        };

        let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
            log::warn!("Unable to enumerate Windows GPU adapters; keeping CPU decode disabled");
            return true;
        };
        for index in 0.. {
            let adapter = match unsafe { factory.EnumAdapters1(index) } {
                Ok(adapter) => adapter,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(error) => {
                    log::warn!("Unable to enumerate Windows GPU adapter {index}: {error}");
                    return true;
                }
            };
            let Ok(description) = (unsafe { adapter.GetDesc1() }) else {
                log::warn!(
                    "Unable to read Windows GPU adapter {index}; keeping CPU decode disabled"
                );
                return true;
            };
            if description.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) == 0 {
                return true;
            }
        }
        false
    }
    #[cfg(target_os = "macos")]
    {
        false
    }
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn hardware_device_is_usable(path: &std::path::Path, hwaccel: &str) -> bool {
    static CACHE: OnceLock<Mutex<HashMap<(std::path::PathBuf, String), bool>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (path.to_path_buf(), hwaccel.to_owned());
    if let Ok(cache) = cache.lock()
        && let Some(usable) = cache.get(&key)
    {
        return *usable;
    }

    use std::process::Command;

    let device = format!("{hwaccel}=felrax_probe");
    let output = Command::new(path)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-init_hw_device",
            device.as_str(),
            "-f",
            "lavfi",
            "-i",
            "color=size=16x16:rate=1",
            "-frames:v",
            "1",
            "-f",
            "null",
            "-",
        ])
        .output();

    let usable = match output {
        Ok(output) if output.status.success() => true,
        Ok(output) => {
            log::warn!(
                "FFmpeg {hwaccel} runtime probe failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            false
        }
        Err(error) => {
            log::warn!("Unable to run FFmpeg {hwaccel} runtime probe: {error}");
            false
        }
    };
    if let Ok(mut cache) = cache.lock() {
        cache.insert(key, usable);
    }
    usable
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub fn check_ffmpeg_hw(codec: VideoCodec) -> Option<FfmpegInfo> {
    check_ffmpeg(codec).filter(|info| info.hwaccel != "none")
}
