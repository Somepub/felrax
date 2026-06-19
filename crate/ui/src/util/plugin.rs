use eframe::egui::ahash::HashSet;
use felrax_core::device::Device;
use felrax_core::felrax_message::envelope::Body;
use felrax_core::group;
use felrax_core::map::layer::LayerManager;
use felrax_core::map::{LayerType, Map, OverlayHandle, ShapeFeature, chat};
use felrax_core::plugin::PluginError;
use felrax_core::plugin::bus::PluginBus;
use felrax_core::util::time::now_ts;
use galileo::Map as GalileoMap;
use std::time::{SystemTime, UNIX_EPOCH};

use felrax_core::felrax_message::{
    ChatMessage, Envelope, Event, Version, command, envelope, event, feature as proto_feature,
};
use log::debug;
use prost_types::Timestamp;
use short_uuid::short;

pub fn publish_chat_message(
    bus: &PluginBus,
    sender_uid: &str,
    recipient_uid: &str,
    text: &str,
    group_id: u32,
) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    let env = Envelope {
        version: Version::Version1 as i32,
        uid: short!().to_string(),
        ts: Some(Timestamp {
            seconds: now.as_secs() as i64,
            nanos: 0,
        }),
        sender_uid: sender_uid.to_string(),
        group: group_id,
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::ChatMessage(ChatMessage {
                uid: short!().to_string(),
                recipient_uid: recipient_uid.to_string(),
                message: text.to_string(),
                ts: Some(Timestamp {
                    seconds: now.as_secs() as i64,
                    nanos: 0,
                }),
            })),
        })),
    };

    bus.publish_event(env);
}

fn get_geo_kind(f: &felrax_core::felrax_message::Feature) -> Result<LayerType, PluginError> {
    match f.geom.as_ref() {
        Some(proto_feature::Geom::Dot(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Milsymbol(_)) => Ok(LayerType::Marker),
        Some(proto_feature::Geom::Rectangle(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Circle(_)) => Ok(LayerType::Draw),
        Some(proto_feature::Geom::Text(_)) => Ok(LayerType::Draw),
        None => Err(PluginError::MissingGeom),
        Some(_) => todo!("unsupported geom type"),
    }
}

pub fn feature_removed_envelope(sender_uid: &str, feature_uid: &str, group_uid: u32) -> Envelope {
    use felrax_core::felrax_message::FeatureRemoved;

    Envelope {
        version: Version::Version1 as i32,
        uid: short!().to_string(),
        ts: Some(now_ts()),
        sender_uid: sender_uid.to_string(),
        group: group_uid,
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureRemoved(FeatureRemoved {
                uid: feature_uid.to_string(),
            })),
        })),
    }
}
