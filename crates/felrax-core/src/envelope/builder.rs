//! Builder handling for Felrax core envelope.

use crate::{
    envelope::{random_message_id, random_object_id},
    felrax_message::{
        Ack, AddFeature, ApplicationContent, CameraSignal, ChatMessage, Command, CompactDrawing,
        CompactFeature, CompactMilGraphic, CompactPoint, Drawing, Envelope, Feature, MilGraphic,
        MoveFeature, PliSymbolKind, PliUpdate, Point, PublishCameraSignal, RemoveFeatures, Rgba,
        SendChatMessage, StaticGroupPayload, StreamAnnounce, Style, TransportPayload,
        UpdateFeature, UpdatePli, UpdateStream, Version, command::Cmd, compact_feature, drawing,
        envelope::Body, feature::Geom,
    },
    group::{GroupId, UNSET, encode_group_id},
    map::{
        MapSymbolSize,
        MapSymbolSize::{FeatureDot, FeatureMilSymbol, FeatureStroke},
        PliSymbolAppearance,
    },
    platform::location::GpsLocation,
    profile::{Identity, PliSymbolSettings},
    time::now_ts,
};

pub struct EnvelopeBuilder;

impl EnvelopeBuilder {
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

    fn application_content(_sequence: u64, command: Command) -> ApplicationContent {
        ApplicationContent {
            sent_at: now_ts().seconds.max(0) as u64,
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

    fn pli_location(
        identity: &Identity,
        location: &GpsLocation,
        symbol: &PliSymbolSettings,
    ) -> PliUpdate {
        PliUpdate {
            latitude_e7: coordinate_e7(location.latitude),
            longitude_e7: coordinate_e7(location.longitude),
            ts: location.timestamp,
            callsign: identity.callsign.clone(),
            accuracy_m: (location.accuracy.is_finite() && location.accuracy > 0.0)
                .then_some(location.accuracy),
            speed_mps: location.speed,
            course_degrees: location.heading_deg.filter(|course| course.is_finite()),
            symbol_style: PliSymbolKind::from(symbol.style) as i32,
            symbol_sidc: Some(symbol.milsymbol_builder.to_sidc()),
            symbol_icon: Some(PliSymbolAppearance::from(symbol).phosphor_icon),
        }
    }

    pub fn pli_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        location: &GpsLocation,
        symbol: &PliSymbolSettings,
    ) -> ApplicationContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::UpdatePli(UpdatePli {
                location: Some(Self::pli_location(identity, location, symbol)),
            }),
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

    pub fn camera_signal_command(
        identity: &Identity,
        group: GroupId,
        sequence: u64,
        signal: CameraSignal,
    ) -> ApplicationContent {
        Self::command_cmd(
            identity,
            group,
            sequence,
            Cmd::PublishCameraSignal(PublishCameraSignal {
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
                ..Default::default()
            },

            Geom::Milsymbol(_) => Style {
                rgba: None,
                stroke: 0.0,
                size: FeatureMilSymbol.points(),
                fill: false,
                fill_rgba: None,
                ..Default::default()
            },

            Geom::PhosphorIcon(icon) => Style {
                rgba: None,
                stroke: 0.0,
                size: MapSymbolSize::phosphor_icon_points(icon.size_points),
                fill: false,
                fill_rgba: None,
                ..Default::default()
            },

            Geom::Image(_) => Style {
                rgba: Some(Rgba {
                    r: 0,
                    g: 168,
                    b: 255,
                    a: 255,
                }),
                stroke: 0.0,
                size: MapSymbolSize::FeaturePhosphorIcon.points(),
                fill: false,
                fill_rgba: None,
                ..Default::default()
            },

            Geom::Rectangle(_) | Geom::Circle(_) => Style {
                rgba: Some(Self::default_outline_rgba()),
                stroke: FeatureStroke.points(),
                size: 1.0,
                fill: false,
                fill_rgba: Some(Self::default_fill_rgba()),
                ..Default::default()
            },

            Geom::Drawing(drawing) => {
                let kind = drawing::Kind::try_from(drawing.kind).ok();
                Style {
                    rgba: Some(Self::default_outline_rgba()),
                    stroke: FeatureStroke.points(),
                    size: 1.0,
                    fill: matches!(kind, Some(drawing::Kind::Ellipse | drawing::Kind::Shape)),
                    fill_rgba: Some(Self::default_fill_rgba()),
                    ..Default::default()
                }
            }

            _ => Style {
                rgba: Some(Self::default_outline_rgba()),
                stroke: FeatureStroke.points(),
                size: FeatureDot.points(),
                fill: false,
                fill_rgba: None,
                ..Default::default()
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
            route: value.route,
            drawing_resolution: value.drawing_resolution,
            width: value.width,
            sidc: value.sidc,
            control_points: value
                .control_points
                .into_iter()
                .map(compact_point)
                .collect(),
        }),
        Geom::PhosphorIcon(value) => compact_feature::Geom::PhosphorIcon(value),
        Geom::Image(value) => compact_feature::Geom::Image(value),
        Geom::Drawing(value) => compact_feature::Geom::Drawing(CompactDrawing {
            kind: value.kind,
            width_m: value.width_m,
            height_m: value.height_m,
            rotation_degrees: value.rotation_degrees,
            points: value.points.into_iter().map(compact_point).collect(),
        }),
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
            route: value.route,
            drawing_resolution: value.drawing_resolution,
            width: value.width,
            sidc: value.sidc,
            control_points: value.control_points.into_iter().map(expand_point).collect(),
        }),
        compact_feature::Geom::PhosphorIcon(value) => Geom::PhosphorIcon(value),
        compact_feature::Geom::Image(value) => Geom::Image(value),
        compact_feature::Geom::Drawing(value) => Geom::Drawing(Drawing {
            kind: value.kind,
            width_m: value.width_m,
            height_m: value.height_m,
            rotation_degrees: value.rotation_degrees,
            points: value.points.into_iter().map(expand_point).collect(),
        }),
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
    use super::{
        EnvelopeBuilder, Feature, Geom, Point, StaticGroupPayload, compact_feature,
        encode_group_id, expand_feature,
    };
    use crate::felrax_message::ImageFeature;

    #[test]
    fn application_envelope_keeps_its_group_routing_id() {
        let group_id = 0x1122_3344_5566_7788_99aa_bbcc_ddee_ff00;
        let envelope = EnvelopeBuilder::static_group(
            group_id,
            StaticGroupPayload {
                ciphertext: vec![1, 2, 3],
                ..Default::default()
            },
        );

        assert_eq!(envelope.group_id, encode_group_id(group_id));
    }

    #[test]
    fn control_measure_code_survives_compact_sync_round_trip() {
        let feature = Feature {
            uid: "boundary".to_owned(),
            pos: Some(Point {
                lat: 58.0,
                lon: 25.0,
            }),
            geom: Some(Geom::Milgraphic(crate::felrax_message::MilGraphic {
                route: None,
                drawing_resolution: 12.5,
                width: 800.0,
                sidc: "130625100018110100000000000000".to_owned(),
                control_points: vec![
                    Point {
                        lat: 58.0,
                        lon: 25.0,
                    },
                    Point {
                        lat: 58.2,
                        lon: 25.6,
                    },
                ],
            })),
            ..Default::default()
        };
        assert_eq!(expand_feature(compact_feature(feature.clone())), feature);
    }

    #[test]
    fn symbol_outline_survives_compact_sync() {
        use crate::felrax_message::{CompactFeature, MilSymbol};
        use prost::Message as _;
        for outline in [None, Some(true), Some(false)] {
            let geom = Geom::Milsymbol(MilSymbol {
                sidc: "140325000025010000000000000000".into(),
                outline,
                ..Default::default()
            });
            let feature = EnvelopeBuilder::feature_build((59.4, 24.7), geom.clone(), None);
            let bytes = compact_feature(feature).encode_to_vec();
            let decoded = CompactFeature::decode(bytes.as_slice()).unwrap();
            assert_eq!(expand_feature(decoded).geom, Some(geom));
        }
    }

    #[test]
    fn image_feature_survives_compact_sync_round_trip() {
        let image = ImageFeature {
            title: "field photo".to_owned(),
            image_data: vec![0, 1, 2, 3],
            width: 2,
            height: 3,
            captured_with_camera: false,
            show_on_map: false,
            display_size_points: 0,
            z_order: 0,
            display_width_m: 0.0,
        };
        let feature = Feature {
            uid: "image-feature".to_owned(),
            pos: Some(Point {
                lat: 59.4,
                lon: 24.7,
            }),
            style: None,
            geom: Some(Geom::Image(image.clone())),
        };

        let expanded = expand_feature(compact_feature(feature));

        assert_eq!(expanded.uid, "image-feature");
        assert_eq!(expanded.geom, Some(Geom::Image(image)));
        assert_eq!(
            expanded.pos,
            Some(Point {
                lat: 59.4,
                lon: 24.7
            })
        );
    }
}
