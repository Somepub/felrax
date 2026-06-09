#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
pub mod iroh_android;

/// Returns the device's maximum supported camera FPS.
/// On Android, reported by the camera hardware. Defaults to 30 until set.
pub fn get_max_fps() -> i32 {
    #[cfg(target_os = "android")]
    { iroh_android::get_max_fps() }
    #[cfg(not(target_os = "android"))]
    { 60 }
}

/// Broadcast to all connected devices that this device started or stopped streaming.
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
