use crate::{
    envelope::sign_encrypted_content,
    felrax_message::{
        Ack, AddFeature, ChatMessage, Command, EncryptedEnvelopeContent, Envelope, Feature, Pli,
        Point, PublishWebRtcSignal, RemoveFeature, Rgba, SendChatMessage, StreamAnnounce, Style,
        UpdatePli, UpdateStream, Version, WebRtcSignal, command::Cmd, envelope::Body,
        feature::Geom,
    },
    group::{GroupId, UNSET, encode_group_id},
    map::MapSymbolSize::{FeatureDot, FeatureMilSymbol, FeatureStroke},
    platform::gps::GpsLocation,
    profile::Identity,
    time::now_ts,
};
use short_uuid::short;
use uuid::Uuid;

pub struct EnvelopeBuilder;

impl EnvelopeBuilder {
    fn encrypted_content(
        sender_uid: impl Into<String>,
        sequence: u64,
        command: Command,
    ) -> EncryptedEnvelopeContent {
        EncryptedEnvelopeContent {
            message_uid: Uuid::new_v4().to_string(),
            sent_at: Some(now_ts()),
            sender_uid: sender_uid.into(),
            signer_public_key: Vec::new(),
            sequence,
            command: Some(command),
            signature: Vec::new(),
        }
    }

    pub fn command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        command: Command,
    ) -> EncryptedEnvelopeContent {
        let mut content = Self::encrypted_content(identity.uid.clone(), sequence, command);
        sign_encrypted_content(
            &mut content,
            Version::Version1.into(),
            &encode_group_id(group),
            identity,
        );
        content
    }

    fn command_cmd(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        cmd: Cmd,
    ) -> EncryptedEnvelopeContent {
        Self::command(identity, group, sequence, Command { cmd: Some(cmd) })
    }

    pub fn ack(uid: impl Into<String>, ok: bool) -> Envelope {
        Envelope {
            version: Version::Version1.into(),
            transport_uid: Uuid::new_v4().to_string(),
            group_id: encode_group_id(UNSET),
            body: Some(Body::Ack(Ack {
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

    pub fn add_feature_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        feature: Feature,
    ) -> EncryptedEnvelopeContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::AddFeature(AddFeature {
                feature: Some(feature),
            }),
        )
    }

    pub fn remove_feature_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        uid: impl Into<String>,
    ) -> EncryptedEnvelopeContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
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

    pub fn pli_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        location: &GpsLocation,
    ) -> EncryptedEnvelopeContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::UpdatePli(UpdatePli {
                location: Some(Self::pli_location(identity, location)),
            }),
        )
    }

    pub fn chat_message_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        message: ChatMessage,
    ) -> EncryptedEnvelopeContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::SendChatMessage(SendChatMessage {
                message: Some(message),
            }),
        )
    }

    pub fn stream_announce_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        stream: StreamAnnounce,
    ) -> EncryptedEnvelopeContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::UpdateStream(UpdateStream {
                stream: Some(stream),
            }),
        )
    }

    pub fn webrtc_signal_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        signal: WebRtcSignal,
    ) -> EncryptedEnvelopeContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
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
