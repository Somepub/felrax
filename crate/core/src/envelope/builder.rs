use crate::{
    device::Device,
    felrax_message::{
        Ack, ChatMessage, Command, Envelope, Event, Feature, FeatureAdded, FeatureRemoved, Pli,
        Point, StreamAnnounce, Version, WebRtcSignal, envelope, event, feature::Geom,
    },
    group::UNSET,
    platform::gps::GpsLocation,
    util::time::now_ts,
};
use uuid::Uuid;

pub struct EnvelopeBuilder;

impl EnvelopeBuilder {
    pub fn event(device: &Device, group: u32, event: Event) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            uid: Uuid::new_v4().to_string(),
            ts: Some(now_ts()),
            sender_uid: device.uid.clone(),
            group,
            body: Some(envelope::Body::Event(event)),
        }
    }

    pub fn command(device: &Device, group: u32, command: Command) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            uid: Uuid::new_v4().to_string(),
            ts: Some(now_ts()),
            sender_uid: device.uid.clone(),
            group,
            body: Some(envelope::Body::Command(command)),
        }
    }

    pub fn ack(uid: impl Into<String>, ok: bool) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            uid: Uuid::new_v4().to_string(),
            ts: Some(now_ts()),
            sender_uid: "host".to_string(),
            group: UNSET,
            body: Some(envelope::Body::Ack(Ack {
                uid: uid.into(),
                ok,
            })),
        }
    }

    pub fn pli(device: &Device, group: u32, location: &GpsLocation) -> Envelope {
        let feature = Feature {
            uid: device.uid.clone(),
            style: None,
            pos: Some(Point {
                lat: location.latitude,
                lon: location.longitude,
            }),
            geom: Some(Geom::Pli(Pli {
                uid: device.uid.clone(),
                callsign: device.callsign.clone(),
                ts: location.timestamp,
            })),
        };

        Envelope {
            version: Version::Version1 as i32,
            uid: Uuid::new_v4().to_string(),
            ts: Some(now_ts()),
            sender_uid: device.uid.clone(),
            group,
            body: Some(envelope::Body::Event(Event {
                ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                    feature: Some(feature),
                })),
            })),
        }
    }

    pub fn feature_added(device: &Device, group: u32, feature: Feature) -> Envelope {
        Self::event(
            device,
            group,
            Event {
                ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                    feature: Some(feature),
                })),
            },
        )
    }

    pub fn feature_removed(device: &Device, group: u32, uid: impl Into<String>) -> Envelope {
        Self::event(
            device,
            group,
            Event {
                ev: Some(event::Ev::FeatureRemoved(FeatureRemoved {
                    uid: uid.into(),
                })),
            },
        )
    }

    pub fn chat_message(device: &Device, group: u32, message: ChatMessage) -> Envelope {
        Self::event(
            device,
            group,
            Event {
                ev: Some(event::Ev::ChatMessage(message)),
            },
        )
    }

    pub fn stream_announce(device: &Device, group: u32, announce: StreamAnnounce) -> Envelope {
        Self::event(
            device,
            group,
            Event {
                ev: Some(event::Ev::StreamAnnounce(announce)),
            },
        )
    }

    pub fn webrtc_signal(device: &Device, group: u32, signal: WebRtcSignal) -> Envelope {
        Self::event(
            device,
            group,
            Event {
                ev: Some(event::Ev::WebrtcSignal(signal)),
            },
        )
    }
}
