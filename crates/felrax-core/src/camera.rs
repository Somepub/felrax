//! Platform camera transports and the shared viewer lifecycle.

#[cfg(target_os = "android")]
pub mod android;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod av1;
#[cfg(not(target_arch = "wasm32"))]
pub mod decode;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub mod desktop;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(crate) mod desktop_stream;
#[cfg(not(target_arch = "wasm32"))]
pub mod iroh;
#[cfg(not(target_arch = "wasm32"))]
pub mod rtp;
#[cfg(not(target_arch = "wasm32"))]
pub mod streams;
#[cfg(not(target_arch = "wasm32"))]
pub mod viewer;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod vp8;

pub use crate::felrax_message::VideoCodec;

#[cfg(not(target_arch = "wasm32"))]
use crate::platform;

#[cfg(target_os = "android")]
use android::request_preview_keyframe;

#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub use desktop::{DesktopCamera, list_cameras, start_capture, stop_capture};

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub use decode::{FfmpegInfo, check_ffmpeg, check_ffmpeg_hw};

#[cfg(not(target_arch = "wasm32"))]
pub use decode::decode_loop;

#[cfg(not(target_arch = "wasm32"))]
pub use iroh::IrohStream;

#[cfg(not(target_arch = "wasm32"))]
pub use rtp::RtpStream;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};

#[cfg(not(target_arch = "wasm32"))]
pub use streams::{CameraStreamManager, ReceivedCameraFrame, StreamInfo, StreamViewStatus};

#[cfg(not(target_arch = "wasm32"))]
pub use viewer::{StreamTransportState, StreamViewer};

pub(crate) const STREAM_ANNOUNCE_INTERVAL: web_time::Duration = web_time::Duration::from_secs(30);
pub(crate) const STREAM_ANNOUNCE_STALE_AFTER: web_time::Duration =
    web_time::Duration::from_secs(90);

pub(crate) fn stream_announcement_is_fresh(sent_at: u64, now: u64) -> bool {
    sent_at != 0
        && now.saturating_sub(sent_at) < STREAM_ANNOUNCE_STALE_AFTER.as_secs()
        && sent_at.saturating_sub(now) <= 30
}

#[cfg(not(target_arch = "wasm32"))]
pub trait StreamReceiver: Send + 'static {
    fn run(
        self: Box<Self>,
        nal_tx: crossbeam_channel::Sender<Vec<u8>>,
        nal_rx: crossbeam_channel::Receiver<Vec<u8>>,
        keep_running: std::sync::Arc<std::sync::atomic::AtomicBool>,
        state: std::sync::Arc<std::sync::Mutex<viewer::StreamTransportState>>,
    );

    fn label(&self) -> &str {
        "stream"
    }
}

#[cfg(target_os = "android")]
static ANDROID_PREVIEW_REFRESH_GENERATION: AtomicU64 = AtomicU64::new(0);

#[cfg(target_os = "android")]
pub fn notify_android_preview_refresh() {
    ANDROID_PREVIEW_REFRESH_GENERATION.fetch_add(1, Ordering::AcqRel);
}

#[cfg(target_os = "android")]
pub fn android_preview_refresh_generation() -> u64 {
    ANDROID_PREVIEW_REFRESH_GENERATION.load(Ordering::Acquire)
}

#[derive(Clone)]
pub struct RgbaFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl VideoCodec {
    pub fn from_wire(value: i32) -> Self {
        Self::try_from(value).unwrap_or_else(|_| Self::default_codec())
    }

    pub const fn is_enabled(self) -> bool {
        match self {
            Self::Av1 => cfg!(feature = "codec-av1"),
            Self::Vp8 => cfg!(feature = "codec-vp8"),
            Self::H264 => cfg!(feature = "codec-h264"),
        }
    }

    pub const fn default_codec() -> Self {
        if cfg!(feature = "codec-vp8") {
            Self::Vp8
        } else if cfg!(feature = "codec-av1") {
            Self::Av1
        } else if cfg!(feature = "codec-h264") {
            Self::H264
        } else {
            Self::Vp8
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Av1 => "AV1",
            Self::Vp8 => "VP8",
        }
    }

    pub fn is_av1(self) -> bool {
        self == Self::Av1
    }

    pub fn is_vp8(self) -> bool {
        self == Self::Vp8
    }
}

pub fn get_max_fps() -> i32 {
    #[cfg(target_os = "android")]
    {
        android::get_max_fps()
    }
    #[cfg(not(target_os = "android"))]
    {
        60
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub struct CameraService {
    preview_nal_tx: Mutex<Option<crossbeam_channel::Sender<Vec<u8>>>>,
}

#[cfg(not(target_arch = "wasm32"))]
pub trait CameraHost: Send + Sync {
    fn start_preview(&self) -> crossbeam_channel::Receiver<Vec<u8>>;
    fn stop_preview(&self);
    fn push_preview_nal(&self, nal: Vec<u8>);
}

#[cfg(not(target_arch = "wasm32"))]
pub type CameraServiceHandle = Arc<dyn CameraHost>;

#[cfg(not(target_arch = "wasm32"))]
impl CameraService {
    pub fn new() -> Self {
        Self {
            preview_nal_tx: Mutex::new(None),
        }
    }

    pub fn start_preview(&self) -> crossbeam_channel::Receiver<Vec<u8>> {
        let (tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(32);
        if let Ok(mut current) = self.preview_nal_tx.lock() {
            *current = Some(tx);
        }
        rx
    }

    pub fn stop_preview(&self) {
        if let Ok(mut current) = self.preview_nal_tx.lock() {
            *current = None;
        }
    }

    pub fn push_preview_nal(&self, nal: Vec<u8>) {
        let Ok(current) = self.preview_nal_tx.lock() else {
            return;
        };
        if let Some(tx) = current.as_ref() {
            let mut pkt = Vec::with_capacity(4 + nal.len());
            pkt.extend_from_slice(&(nal.len() as u32).to_be_bytes());
            pkt.extend_from_slice(&nal);
            let _ = tx.try_send(pkt);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl CameraHost for CameraService {
    fn start_preview(&self) -> crossbeam_channel::Receiver<Vec<u8>> {
        self.start_preview()
    }

    fn stop_preview(&self) {
        self.stop_preview();
    }

    fn push_preview_nal(&self, nal: Vec<u8>) {
        self.push_preview_nal(nal);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for CameraService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn start_preview() -> crossbeam_channel::Receiver<Vec<u8>> {
    let Some(context) = platform::try_get_platform_context() else {
        let (_tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(1);
        return rx;
    };
    let receiver = context.camera.start_preview();
    #[cfg(target_os = "android")]
    request_preview_keyframe();
    receiver
}

#[cfg(not(target_arch = "wasm32"))]
pub fn stop_preview() {
    if let Some(context) = platform::try_get_platform_context() {
        context.camera.stop_preview();
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn push_preview_nal(nal: Vec<u8>) {
    if let Some(context) = platform::try_get_platform_context() {
        context.camera.push_preview_nal(nal);
    }
}
