use super::MapController;
use crate::{
    felrax_message::{ApplicationContent, Envelope, Feature, envelope::Body},
    group::GroupId,
    map::MapObjectInfo,
};

pub(super) fn body_kind(env: &Envelope) -> &'static str {
    match env.body.as_ref() {
        Some(Body::Ack(_)) => "ack",

        Some(Body::ReplayStatus(_)) => "replay-status",
        Some(Body::Discovery(_)) => "discovery",
        Some(Body::StaticGroup(_)) => "static-group",
        Some(Body::Transport(_)) => "transport",
        None => "none",
    }
}

impl MapController {
    pub(super) fn object_is_newer(&self, uid: &str, incoming_timestamp: u64) -> bool {
        self.removed_object_timestamps
            .get(uid)
            .is_some_and(|timestamp| *timestamp >= incoming_timestamp)
            || self
                .selection
                .object_info
                .read()
                .get(uid)
                .is_some_and(|info| info.updated_at > incoming_timestamp)
    }
}

pub(super) fn network_feature_info(
    feature: Feature,
    content: &ApplicationContent,
    group_id: GroupId,
    own_uid: &str,
    transport_size: usize,
    sender_uid: &str,
    sender_callsign: Option<&str>,
) -> MapObjectInfo {
    let mut info = MapObjectInfo::feature(
        feature,
        content_timestamp(content),
        sender_uid.to_owned(),
        vec![group_id],
        sender_uid == own_uid,
        transport_size,
    );
    info.sender_callsign = sender_callsign
        .map(str::trim)
        .filter(|callsign| !callsign.is_empty())
        .map(str::to_owned);
    info
}

pub(super) fn content_timestamp(content: &ApplicationContent) -> u64 {
    content.sent_at
}
