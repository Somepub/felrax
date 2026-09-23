use crate::{
    envelope::{random_message_id, random_object_id},
    felrax_message::{
        Ack, AddFeature, ApplicationContent, ChatMessage, Command, CompactFeature,
        CompactMilGraphic, CompactPoint, Envelope, Feature, MilGraphic, MlsMessageKind, MlsPayload,
        MoveFeature, PliUpdate, Point, PublishWebRtcSignal, RemoveFeatures, Rgba, SendChatMessage,
        StaticGroupPayload, StreamAnnounce, Style, TrackHistoryBatch, TransportPayload,
        UpdateFeature, UpdatePli, UpdateStream, Version, WebRtcSignal, command::Cmd,
        compact_feature, envelope::Body,
        feature::Geom,
    },
    group::{GroupId, UNSET, encode_group_id},
    map::MapSymbolSize::{FeatureDot, FeatureMilSymbol, FeaturePhosphorIcon, FeatureStroke},
    platform::gps::GpsLocation,
    profile::Identity,
    time::now_ts,
};

pub struct EnvelopeBuilder;

impl EnvelopeBuilder {
    pub fn mls(group: GroupId, kind: MlsMessageKind, epoch: u64, message: Vec<u8>) -> Envelope {
        Envelope {
            version: Version::Version1.into(),
            transport_uid: random_message_id(),
            group_id: encode_group_id(group),
            body: Some(Body::Mls(MlsPayload {
                kind: kind.into(),
                epoch,
                message,
            })),
        }
    }

    pub fn static_group(group: GroupId, payload: StaticGroupPayload) -> Envelope {
        Envelope {
            version: Version::Version1.into(),
            transport_uid: random_message_id(),
            group_id: encode_group_id(group),
            body: Some(Body::StaticGroup(payload)),
        }
    }

    pub fn transport(group: GroupId, payload: TransportPayload) -> Envelope {
        Envelope {
            version: Version::Version1.into(),
            transport_uid: random_message_id(),
            group_id: encode_group_id(group),
            body: Some(Body::Transport(payload)),
        }
    }

    fn application_content(sequence: u64, command: Command) -> ApplicationContent {
        ApplicationContent {
            sent_at: now_ts().seconds.max(0) as u64,
            sequence,
            command: Some(command),
        }
    }

    pub fn command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        command: Command,
    ) -> ApplicationContent {
        let _ = (identity, group);
        Self::application_content(sequence, command)
    }

    fn command_cmd(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        cmd: Cmd,
    ) -> ApplicationContent {
        Self::command(identity, group, sequence, Command { cmd: Some(cmd) })
    }

    pub fn ack(uid: impl Into<Vec<u8>>, ok: bool) -> Envelope {
        Envelope {
            version: Version::Version1.into(),
            transport_uid: random_message_id(),
            group_id: encode_group_id(UNSET),
            body: Some(Body::Ack(Ack {
                uid: uid.into(),
                ok,
            })),
        }
    }

    pub fn feature_build(pos: (f64, f64), geom: Geom, style: Option<Style>) -> Feature {
        Feature {
            uid: random_object_id(),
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
    ) -> ApplicationContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::AddFeature(AddFeature {
                feature: Some(compact_feature(feature)),
            }),
        )
    }

    pub fn update_feature_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        feature: Feature,
    ) -> ApplicationContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::UpdateFeature(UpdateFeature {
                feature: Some(compact_feature(feature)),
            }),
        )
    }

    pub fn move_feature_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        uid: impl Into<String>,
        latitude: f64,
        longitude: f64,
    ) -> ApplicationContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::MoveFeature(MoveFeature {
                uid: uid.into(),
                latitude_e7: coordinate_e7(latitude),
                longitude_e7: coordinate_e7(longitude),
            }),
        )
    }

    pub fn remove_features_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        uids: Vec<String>,
    ) -> ApplicationContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::RemoveFeatures(RemoveFeatures { uids }),
        )
    }

    fn pli_location(location: &GpsLocation) -> PliUpdate {
        PliUpdate {
            latitude_e7: coordinate_e7(location.latitude),
            longitude_e7: coordinate_e7(location.longitude),
            ts: location.timestamp,
            callsign: String::new(),
            accuracy_m: (location.accuracy.is_finite() && location.accuracy > 0.0)
                .then_some(location.accuracy),
            speed_mps: location.speed,
            provider: location.provider.label().to_owned(),
            elapsed_realtime_ns: location.elapsed_realtime_ns.unwrap_or_default(),
        }
    }

    pub(crate) fn pli_location_for_history(
        identity: &Identity,
        location: &GpsLocation,
    ) -> PliUpdate {
        let mut update = Self::pli_location(location);
        update.callsign = identity.callsign.clone();
        update
    }

    pub fn pli_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        location: &GpsLocation,
    ) -> ApplicationContent {
        let mut location = Self::pli_location(location);
        location.callsign = identity.callsign.clone();
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::UpdatePli(UpdatePli {
                location: Some(location),
            }),
        )
    }

    pub fn track_history_batch_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        locations: Vec<PliUpdate>,
    ) -> ApplicationContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::TrackHistoryBatch(TrackHistoryBatch { locations }),
        )
    }

    pub fn chat_message_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        message: ChatMessage,
    ) -> ApplicationContent {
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
    ) -> ApplicationContent {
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
    ) -> ApplicationContent {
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

            Geom::PhosphorIcon(_) => Style {
                rgba: None,
                stroke: 0.0,
                size: FeaturePhosphorIcon.points(),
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

pub fn compact_feature(feature: Feature) -> CompactFeature {
    let geom = feature.geom.map(|geom| match geom {
        Geom::Dot(value) => compact_feature::Geom::Dot(value),
        Geom::Rectangle(value) => compact_feature::Geom::Rectangle(value),
        Geom::Circle(value) => compact_feature::Geom::Circle(value),
        Geom::Text(value) => compact_feature::Geom::Text(value),
        Geom::Milsymbol(value) => compact_feature::Geom::Milsymbol(value),
        Geom::Milgraphic(value) => compact_feature::Geom::Milgraphic(CompactMilGraphic {
            sidc: value.sidc,
            control_points: value
                .control_points
                .into_iter()
                .map(compact_point)
                .collect(),
        }),
        Geom::PhosphorIcon(value) => compact_feature::Geom::PhosphorIcon(value),
    });
    CompactFeature {
        uid: feature.uid,
        style: feature.style,
        pos: feature.pos.map(compact_point),
        geom,
    }
}

pub fn expand_feature(feature: CompactFeature) -> Feature {
    let geom = feature.geom.map(|geom| match geom {
        compact_feature::Geom::Dot(value) => Geom::Dot(value),
        compact_feature::Geom::Rectangle(value) => Geom::Rectangle(value),
        compact_feature::Geom::Circle(value) => Geom::Circle(value),
        compact_feature::Geom::Text(value) => Geom::Text(value),
        compact_feature::Geom::Milsymbol(value) => Geom::Milsymbol(value),
        compact_feature::Geom::Milgraphic(value) => Geom::Milgraphic(MilGraphic {
            sidc: value.sidc,
            control_points: value.control_points.into_iter().map(expand_point).collect(),
        }),
        compact_feature::Geom::PhosphorIcon(value) => Geom::PhosphorIcon(value),
    });
    Feature {
        uid: feature.uid,
        style: feature.style,
        pos: feature.pos.map(expand_point),
        geom,
    }
}

fn compact_point(point: Point) -> CompactPoint {
    CompactPoint {
        latitude_e7: coordinate_e7(point.lat),
        longitude_e7: coordinate_e7(point.lon),
    }
}

fn expand_point(point: CompactPoint) -> Point {
    Point {
        lat: point.latitude_e7 as f64 / 10_000_000.0,
        lon: point.longitude_e7 as f64 / 10_000_000.0,
    }
}

pub(crate) fn coordinate_e7(value: f64) -> i32 {
    (value * 10_000_000.0)
        .round()
        .clamp(i32::MIN as f64, i32::MAX as f64) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_envelope_keeps_its_group_routing_id() {
        let group_id = 0x1122_3344_5566_7788_99aa_bbcc_ddee_ff00;
        let envelope =
            EnvelopeBuilder::mls(group_id, MlsMessageKind::MlsApplication, 3, vec![1, 2, 3]);

        assert_eq!(envelope.group_id, encode_group_id(group_id));
    }
}
