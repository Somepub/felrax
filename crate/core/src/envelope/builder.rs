use crate::{
    felrax_message::{
        Ack, ChatMessage, Command, Envelope, Event, Feature, FeatureAdded, FeatureRemoved, Pli,
        Point, StreamAnnounce, Version, WebRtcSignal, envelope, event, feature::Geom,
    },
    group::UNSET,
    platform::gps::GpsLocation,
    profile::Identity,
    util::time::now_ts,
};
use uuid::Uuid;

pub struct EnvelopeBuilder;

impl EnvelopeBuilder {
    pub fn event(identity: &Identity, group: u32, event: Event) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            uid: Uuid::new_v4().to_string(),
            ts: Some(now_ts()),
            sender_uid: identity.uid.clone(),
            group,
            body: Some(envelope::Body::Event(event)),
        }
    }

    pub fn command(identity: &Identity, group: u32, command: Command) -> Envelope {
        Envelope {
            version: Version::Version1 as i32,
            uid: Uuid::new_v4().to_string(),
            ts: Some(now_ts()),
            sender_uid: identity.uid.clone(),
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

    pub fn feature_added(identity: &Identity, group: u32, feature: Feature) -> Envelope {
        Self::event(
            identity,
            group,
            Event {
                ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                    feature: Some(feature),
                })),
            },
        )
    }

    pub fn feature_removed(identity: &Identity, group: u32, uid: impl Into<String>) -> Envelope {
        Self::event(
            identity,
            group,
            Event {
                ev: Some(event::Ev::FeatureRemoved(FeatureRemoved {
                    uid: uid.into(),
                })),
            },
        )
    }

    pub fn pli(identity: &Identity, group: u32, location: &GpsLocation) -> Envelope {
        let feature = Feature {
            uid: identity.uid.clone(),
            style: None,
            pos: Some(Point {
                lat: location.latitude,
                lon: location.longitude,
            }),
            geom: Some(Geom::Pli(Pli {
                uid: identity.uid.clone(),
                callsign: identity.callsign.clone(),
                ts: location.timestamp,
            })),
        };

        Self::feature_added(identity, group, feature)
    }

    pub fn chat_message(identity: &Identity, group: u32, message: ChatMessage) -> Envelope {
        Self::event(
            identity,
            group,
            Event {
                ev: Some(event::Ev::ChatMessage(message)),
            },
        )
    }

    pub fn stream_announce(identity: &Identity, group: u32, announce: StreamAnnounce) -> Envelope {
        Self::event(
            identity,
            group,
            Event {
                ev: Some(event::Ev::StreamAnnounce(announce)),
            },
        )
    }

    pub fn webrtc_signal(identity: &Identity, group: u32, signal: WebRtcSignal) -> Envelope {
        Self::event(
            identity,
            group,
            Event {
                ev: Some(event::Ev::WebrtcSignal(signal)),
            },
        )
    }
}
