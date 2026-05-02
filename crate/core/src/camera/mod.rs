use crossbeam_channel::{Receiver, bounded};
use std::sync::OnceLock;

#[cfg(target_os = "android")]
pub mod android;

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
    active: bool,
) {
    use crate::felrax_message::{Envelope, Event, StreamAnnounce, Version, envelope, event};
    use prost_types::Timestamp;
    use std::time::{SystemTime, UNIX_EPOCH};

    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    let stream_url = if active {
        format!("http://{}:{}/{}", mediamtx_host, mediamtx_port, sender_uid)
    } else {
        String::new()
    };

    let env = Envelope {
        version: Version::Version1 as i32,
        uid: uuid::Uuid::new_v4().to_string(),
        ts: Some(Timestamp {
            seconds: d.as_secs() as i64,
            nanos: 0,
        }),
        sender_uid: sender_uid.to_string(),
        group: 0,
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::StreamAnnounce(StreamAnnounce {
                stream_uid: sender_uid.to_string(),
                stream_url,
                active,
            })),
        })),
    };

    bus.publish_event(env);
}
