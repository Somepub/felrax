//! Platform camera transports and the shared viewer lifecycle.

use crate::platform;
#[cfg(target_os = "android")]
pub mod android;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub mod desktop;

pub mod decode;
pub mod iroh;
pub mod rtp;
pub mod transport;
pub mod viewer;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub use desktop::{DesktopCamera, list_cameras, start_capture, stop_capture};

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub use decode::{FfmpegInfo, check_ffmpeg_hw};

pub use decode::{decode_loop, decode_loop_software};
pub use iroh::IrohStream;
pub use rtp::RtpStream;
use std::sync::{Arc, Mutex};
pub use viewer::StreamViewer;

#[derive(Clone)]
pub struct RgbaFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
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

pub struct CameraService {
    preview_nal_tx: Mutex<Option<crossbeam_channel::Sender<Vec<u8>>>>,
}

pub trait CameraHost: Send + Sync {
    fn start_preview(&self) -> crossbeam_channel::Receiver<Vec<u8>>;
    fn stop_preview(&self);
    fn push_preview_nal(&self, nal: Vec<u8>);
}

pub type CameraServiceHandle = Arc<dyn CameraHost>;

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

impl Default for CameraService {
    fn default() -> Self {
        Self::new()
    }
}

pub fn start_preview() -> crossbeam_channel::Receiver<Vec<u8>> {
    platform::try_get_platform_context()
        .map(|context| context.camera.start_preview())
        .unwrap_or_else(|| {
            let (_tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(1);
            rx
        })
}

pub fn stop_preview() {
    if let Some(context) = platform::try_get_platform_context() {
        context.camera.stop_preview();
    }
}

pub fn push_preview_nal(nal: Vec<u8>) {
    if let Some(context) = platform::try_get_platform_context() {
        context.camera.push_preview_nal(nal);
    }
}
