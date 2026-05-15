use crossbeam_channel::{Receiver, bounded};
use std::sync::OnceLock;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
pub mod iroh_android;

pub struct CameraFrame {
    pub stream_uid: String,
    pub jpeg_data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub frame_seq: u64,
}

// Kept for potential future use (desktop JPEG streaming, etc.)
static CAMERA_TX: OnceLock<crossbeam_channel::Sender<CameraFrame>> = OnceLock::new();

pub fn init_camera_channel() -> Receiver<CameraFrame> {
    let (tx, rx) = bounded(4);
    let _ = CAMERA_TX.set(tx);
    rx
}

pub fn push_frame(frame: CameraFrame) {
    if let Some(tx) = CAMERA_TX.get() {
        let _ = tx.try_send(frame);
    }
}

/// Broadcast to all connected devices that this device started streaming.
/// Stream URL points at MediaMTX's WebRTC player for the device's uid.
pub fn announce_stream(
    bus: &crate::plugin::bus::PluginBus,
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

    bus.publish_event(env);
}
