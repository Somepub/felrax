#[cfg(target_os = "android")]
pub mod android;
#[cfg(not(target_os = "android"))]
pub mod desktop;

pub mod decode;
pub mod iroh;
pub mod rtp;
pub mod transport;
pub mod viewer;

#[cfg(not(target_os = "android"))]
pub use desktop::{DesktopCamera, grab_frame, list_cameras, start_capture, stop_capture};

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub use decode::{FfmpegInfo, check_ffmpeg_hw};

pub use decode::{decode_loop, decode_loop_software};
pub use iroh::IrohStream;
pub use rtp::RtpStream;
use std::sync::Mutex;
pub use viewer::StreamViewer;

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

static PREVIEW_NAL_TX: Mutex<Option<crossbeam_channel::Sender<Vec<u8>>>> = Mutex::new(None);

pub fn start_preview() -> crossbeam_channel::Receiver<Vec<u8>> {
    let (tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(120);
    *PREVIEW_NAL_TX
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(tx);
    rx
}

pub fn stop_preview() {
    *PREVIEW_NAL_TX
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

pub fn push_preview_nal(nal: Vec<u8>) {
    if let Some(ref tx) = *PREVIEW_NAL_TX
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
    {
        let mut pkt = Vec::with_capacity(4 + nal.len());
        pkt.extend_from_slice(&(nal.len() as u32).to_be_bytes());
        pkt.extend_from_slice(&nal);
        let _ = tx.try_send(pkt);
    }
}
