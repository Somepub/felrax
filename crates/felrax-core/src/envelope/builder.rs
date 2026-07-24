use crate::{
    felrax_message::{
        Ack, AddFeature, ChatMessage, ChatMessageSent, Command, Envelope, Event, Feature,
        FeatureAdded, FeatureRemoved, Pli, PliUpdated, Point, PublishWebRtcSignal, RemoveFeature,
        Rgba, SendChatMessage, StreamAnnounce, StreamUpdated, Style, UpdatePli, UpdateStream,
        Version, WebRtcSignal, WebRtcSignalPublished, command::Cmd, envelope::Body, event::Ev,
        feature::Geom,
    },
    group::UNSET,
    map::MapSymbolSize::{FeatureDot, FeatureMilSymbol, FeatureStroke},
    platform::gps::GpsLocation,
    profile::Identity,
    time::now_ts,
};
use short_uuid::short;
use uuid::Uuid;

pub struct EnvelopeBuilder;

impl EnvelopeBuilder {
    fn envelope(sender_uid: impl Into<String>, group: u32, body: Body) -> Envelope {
        Envelope {
            version: Version::Version1.into(),
            uid: Uuid::new_v4().to_string(),
            ts: Some(now_ts()),
            sender_uid: sender_uid.into(),
            group,
            body: Some(body),
        }
    }

    pub fn event(identity: &Identity, group: u32, event: Event) -> Envelope {
        Self::envelope(identity.uid.clone(), group, Body::Event(event))
    }

    pub fn command(identity: &Identity, group: u32, command: Command) -> Envelope {
        Self::envelope(identity.uid.clone(), group, Body::Command(command))
    }

    fn event_ev(identity: &Identity, group: u32, ev: Ev) -> Envelope {
        Self::event(identity, group, Event { ev: Some(ev) })
    }

    fn command_cmd(identity: &Identity, group: u32, cmd: Cmd) -> Envelope {
        Self::command(identity, group, Command { cmd: Some(cmd) })
    }

    pub fn ack(uid: impl Into<String>, ok: bool) -> Envelope {
        Self::envelope(
            "host",
            UNSET,
            Body::Ack(Ack {
                uid: uid.into(),
                ok,
            }),
        )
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
        Self::event_ev(
            identity,
            group,
            Ev::FeatureAdded(FeatureAdded {
                feature: Some(feature),
            }),
        )
    }

    pub fn feature_removed(identity: &Identity, group: u32, uid: impl Into<String>) -> Envelope {
        Self::event_ev(
            identity,
            group,
            Ev::FeatureRemoved(FeatureRemoved { uid: uid.into() }),
        )
    }

    pub fn add_feature_command(identity: &Identity, group: u32, feature: Feature) -> Envelope {
        Self::command_cmd(
            identity,
            group,
            Cmd::AddFeature(AddFeature {
                feature: Some(feature),
            }),
        )
    }

    pub fn remove_feature_command(
        identity: &Identity,
        group: u32,
        uid: impl Into<String>,
    ) -> Envelope {
        Self::command_cmd(
            identity,
            group,
            Cmd::RemoveFeature(RemoveFeature { uid: uid.into() }),
        )
    }

    fn pli_location(identity: &Identity, location: &GpsLocation) -> Pli {
        Pli {
            uid: identity.uid.clone(),
            callsign: identity.callsign.clone(),
            pos: Some(Point {
                lat: location.latitude,
                lon: location.longitude,
            }),
            ts: location.timestamp,
        }
    }

    pub fn pli_command(identity: &Identity, group: u32, location: &GpsLocation) -> Envelope {
        Self::command_cmd(
            identity,
            group,
            Cmd::UpdatePli(UpdatePli {
                location: Some(Self::pli_location(identity, location)),
            }),
        )
    }

    pub fn pli(identity: &Identity, group: u32, location: &GpsLocation) -> Envelope {
        Self::event_ev(
            identity,
            group,
            Ev::PliUpdated(PliUpdated {
                location: Some(Self::pli_location(identity, location)),
            }),
        )
    }

    pub fn chat_message(identity: &Identity, group: u32, message: ChatMessage) -> Envelope {
        Self::event_ev(
            identity,
            group,
            Ev::ChatMessageSent(ChatMessageSent {
                message: Some(message),
            }),
        )
    }

    pub fn chat_message_command(identity: &Identity, group: u32, message: ChatMessage) -> Envelope {
        Self::command_cmd(
            identity,
            group,
            Cmd::SendChatMessage(SendChatMessage {
                message: Some(message),
            }),
        )
    }

    pub fn stream_announce(identity: &Identity, group: u32, announce: StreamAnnounce) -> Envelope {
        Self::event_ev(
            identity,
            group,
            Ev::StreamUpdated(StreamUpdated {
                stream: Some(announce),
            }),
        )
    }

    pub fn stream_announce_command(
        identity: &Identity,
        group: u32,
        stream: StreamAnnounce,
    ) -> Envelope {
        Self::command_cmd(
            identity,
            group,
            Cmd::UpdateStream(UpdateStream {
                stream: Some(stream),
            }),
        )
    }

    pub fn webrtc_signal(identity: &Identity, group: u32, signal: WebRtcSignal) -> Envelope {
        Self::event_ev(
            identity,
            group,
            Ev::WebrtcSignalPublished(WebRtcSignalPublished {
                signal: Some(signal),
            }),
        )
    }

    pub fn webrtc_signal_command(
        identity: &Identity,
        group: u32,
        signal: WebRtcSignal,
    ) -> Envelope {
        Self::command_cmd(
            identity,
            group,
            Cmd::PublishWebrtcSignal(PublishWebRtcSignal {
                signal: Some(signal),
            }),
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
                rgba: Some(Self::default_outline_rgba()),
                stroke: FeatureStroke.points(),
                size: FeatureDot.points(),
                fill: false,
                fill_rgba: None,
            },

            Geom::Milsymbol(_) => Style {
                rgba: None,
                stroke: 0.0,
                size: FeatureMilSymbol.points(),
                fill: false,
                fill_rgba: None,
            },

            Geom::Rectangle(_) | Geom::Circle(_) => Style {
                rgba: Some(Self::default_outline_rgba()),
                stroke: FeatureStroke.points(),
                size: 1.0,
                fill: false,
                fill_rgba: Some(Self::default_fill_rgba()),
            },

            _ => Style {
                rgba: Some(Self::default_outline_rgba()),
                stroke: FeatureStroke.points(),
                size: FeatureDot.points(),
                fill: false,
                fill_rgba: None,
            },
        }
    }
}
