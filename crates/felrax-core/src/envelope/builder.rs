use crate::{
    felrax_message::{
        Ack, AddFeature, ChatMessage, Command, Envelope, Event, Feature, FeatureAdded,
        FeatureRemoved, Pli, Point, RemoveFeature, Rgba, StreamAnnounce, Style, Version,
        WebRtcSignal, command::Cmd, envelope, event, feature::Geom,
    },
    group::UNSET,
    platform::gps::GpsLocation,
    profile::Identity,
    util::time::now_ts,
};
use short_uuid::short;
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

    pub fn feature_build(pos: (f64, f64), geom: Geom, style: Option<Style>) -> Feature {
        Feature {
            uid: short!().to_string(),
            pos: Some(Point {
                lat: pos.0,
                lon: pos.1,
            }),
            geom: Some(geom),
            style,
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

    pub fn add_feature_command(identity: &Identity, group: u32, feature: Feature) -> Envelope {
        Self::command(
            identity,
            group,
            Command {
                cmd: Some(Cmd::AddFeature(AddFeature {
                    feature: Some(feature),
                })),
            },
        )
    }

    pub fn remove_feature_command(
        identity: &Identity,
        group: u32,
        uid: impl Into<String>,
    ) -> Envelope {
        Self::command(
            identity,
            group,
            Command {
                cmd: Some(Cmd::RemoveFeature(RemoveFeature { uid: uid.into() })),
            },
        )
    }

    pub fn pli_command(identity: &Identity, group: u32, location: &GpsLocation) -> Envelope {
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

        Self::add_feature_command(identity, group, feature)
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

    pub fn default_outline_rgba() -> Rgba {
        Rgba {
            r: 255,
            g: 0,
            b: 0,
            a: 255,
        }
    }

    pub fn default_fill_rgba() -> Rgba {
        Rgba {
            r: 255,
            g: 0,
            b: 0,
            a: 40,
        }
    }

    pub fn default_style_for_geom(geom: &Geom) -> Style {
        match geom {
            Geom::Dot(_) => Style {
                rgba: Some(EnvelopeBuilder::default_outline_rgba()),
                stroke: 2.0,
                size: 10.0,
                fill: false,
                fill_rgba: None,
            },

            Geom::Milsymbol(_) => Style {
                rgba: None,
                stroke: 0.0,
                size: 19.0,
                fill: false,
                fill_rgba: None,
            },

            Geom::Rectangle(_) | Geom::Circle(_) => Style {
                rgba: Some(EnvelopeBuilder::default_outline_rgba()),
                stroke: 2.0,
                size: 1.0,
                fill: false,
                fill_rgba: Some(EnvelopeBuilder::default_fill_rgba()),
            },

            _ => crate::felrax_message::Style {
                rgba: Some(EnvelopeBuilder::default_outline_rgba()),
                stroke: 2.0,
                size: 10.0,
                fill: false,
                fill_rgba: None,
            },
        }
    }
}
