use crate::{
    felrax_message::{Envelope, StreamAnnounce, WebRtcSignal},
    gps::GpsLocation,
};

#[derive(Debug, Clone)]
pub enum ControllerEvent {
    Gps(GpsLocation),
    Plugin(Envelope),
}

#[derive(Debug, Clone)]
pub enum CameraEvent {
    StreamAnnounce(StreamAnnounce),
    WebRtcSignal(WebRtcSignal),
}
