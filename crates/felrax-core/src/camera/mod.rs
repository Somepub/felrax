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

pub use decode::{FfmpegInfo, check_ffmpeg_hw, decode_loop, decode_loop_software};
pub use iroh::IrohStream;
pub use rtp::RtpStream;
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

use std::sync::Mutex;

use crate::network::{self, bus::NetworkBus};

static PREVIEW_NAL_TX: Mutex<Option<crossbeam_channel::Sender<Vec<u8>>>> = Mutex::new(None);

pub fn start_preview() -> crossbeam_channel::Receiver<Vec<u8>> {
    let (tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(120);
    *PREVIEW_NAL_TX.lock().unwrap() = Some(tx);
    rx
}

pub fn stop_preview() {
    *PREVIEW_NAL_TX.lock().unwrap() = None;
}

pub fn push_preview_nal(nal: Vec<u8>) {
    if let Some(ref tx) = *PREVIEW_NAL_TX.lock().unwrap() {
        let mut pkt = Vec::with_capacity(4 + nal.len());
        pkt.extend_from_slice(&(nal.len() as u32).to_be_bytes());
        pkt.extend_from_slice(&nal);
        let _ = tx.try_send(pkt);
    }
}

pub fn announce_stream(
    bus: NetworkBus,
    sender_uid: &str,
    mediamtx_host: &str,
    mediamtx_port: i32,
    transport: crate::felrax_message::StreamTransport,
    active: bool,
) {
    use crate::felrax_message::{Command, Envelope, StreamAnnounce, Version, command, envelope};
    use prost_types::Timestamp;
    use std::time::{SystemTime, UNIX_EPOCH};

    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    let is_rtp = transport == crate::felrax_message::StreamTransport::RtpUdp;

    let env = Envelope {
        version: Version::Version1 as i32,
        uid: uuid::Uuid::new_v4().to_string(),
        ts: Some(Timestamp {
            seconds: d.as_secs() as i64,
            nanos: 0,
        }),
        sender_uid: sender_uid.to_string(),
        group: 0,
        body: Some(envelope::Body::Command(Command {
            cmd: Some(command::Cmd::StreamAnnounce(StreamAnnounce {
                stream_uid: sender_uid.to_string(),
                active,
                transport: transport as i32,
                stream_url: if !is_rtp && active {
                    format!("http://{}:{}/{}", mediamtx_host, mediamtx_port, sender_uid)
                } else {
                    String::new()
                },
                multicast_group: if is_rtp {
                    "239.1.1.100".to_string()
                } else {
                    String::new()
                },
                rtp_port: if is_rtp { 5004 } else { 0 },
                sender_ip: String::new(),
            })),
        })),
    };

    network::publish(env);
}
