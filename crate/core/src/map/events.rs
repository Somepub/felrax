use crate::{felrax_message::Envelope, gps::GpsLocation, map::shape::ShapeFeature};

#[derive(Debug, Clone)]
pub enum AppEvent {
    Gps(GpsLocation),

    Network(NetworkEvent),

    Input(InputEvent),

    Camera(CameraEvent),
}

#[derive(Debug, Clone)]
pub enum NetworkEvent {
    Envelope(Envelope),
}

#[derive(Debug, Clone)]
pub enum CameraEvent {
    StreamAnnounce(StreamAnnounceEvent),

    WebRtcSignal(WebRtcSignalEvent),
}

#[derive(Debug, Clone)]
pub struct StreamAnnounceEvent {
    pub stream_uid: String,
    pub active: bool,
}

#[derive(Debug, Clone)]
pub struct WebRtcSignalEvent {
    pub from_uid: String,

    pub payload: String,

    pub signal_type: i32,
}

#[derive(Debug, Clone)]
pub enum InputEvent {
    AddFeature { feature: ShapeFeature },

    RemoveFeature { uid: String },

    SelectFeature { uid: String },

    ClearSelection,
}
