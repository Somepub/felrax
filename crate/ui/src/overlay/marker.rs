use eframe::egui::Color32;
use felrax_core::device::Device;
use felrax_core::felrax_message::feature::Geom as ProtoGeom;
use felrax_core::felrax_message::{
    Dot, Envelope, Event, Feature, FeatureAdded, Pli, Point as ProtoPoint, Rgba as ProtoRgba,
    Style, Version, envelope, event,
};
use felrax_core::plugin::bus::PluginBus;
use galileo_types::cartesian::CartesianPoint2d;
use log::info;
use parking_lot::RwLock;
use prost_types::Timestamp;
use short_uuid::short;
use std::fmt::Debug;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use galileo::control::{EventPropagation, UserEvent, UserEventHandler};
use galileo::{Color, Map};
use galileo_types::geometry::Geom;

use crate::overlay::layer::LayerManager;
use crate::overlay::{ShapeFeature, ShapeStyle, screen_px_to_symbol_diameter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkerMode {
    #[default]
    None,
    Dot,
    Text,
}

impl MarkerMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            MarkerMode::None => "None",
            MarkerMode::Dot => "Dot",
            MarkerMode::Text => "Text",
        }
    }
}

pub struct MarkerMeta {
    pub mode: MarkerMode,
    pub color: Color32,
    pub size: f32,
}

pub type MarkerMetaHandle = Arc<RwLock<MarkerMeta>>;

pub fn create_marker_handler(
    marker_meta: Arc<RwLock<MarkerMeta>>,
    layer_manager: LayerManager,
    plugin_bus: Option<Arc<PluginBus>>,
    device: Device,
) -> impl UserEventHandler {
    move |ev: &UserEvent, map: &mut Map| {
        let UserEvent::Click(_, event) = ev else {
            return EventPropagation::Propagate;
        };

        let meta = marker_meta.read();
        let mode = meta.mode;
        if mode == MarkerMode::None {
            return EventPropagation::Propagate;
        }

        let Some(position) = map.view().screen_to_map(event.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let layer = layer_manager.set_marker_layer(map);

        match mode {
            MarkerMode::Dot => {
                let size = screen_px_to_symbol_diameter(map, meta.size);
                let outline = Color::rgba(
                    meta.color.r(),
                    meta.color.g(),
                    meta.color.b(),
                    meta.color.a(),
                );

                let dot_id = {
                    let mut l = layer.write();
                    let shape = ShapeFeature {
                        geom: Geom::Point(position),
                        style: ShapeStyle::Point {
                            color: outline,
                            size: size as f64,
                        },
                    };
                    info!("Adding feature, feat: {:?}", shape);
                    l.features_mut().add(shape)
                };

                info!("Feature added, id: {:?}", dot_id);
                layer.read().update_feature(dot_id);

                if let Some(ref bus) = plugin_bus {
                    let env = feature_added_point(
                        &device.uid,
                        &dot_id.uuid_string(),
                        position.x(),
                        position.y(),
                        meta.size,
                        meta.color,
                    );
                    bus.publish_event(env);
                }

                map.redraw();

                EventPropagation::Stop
            }
            MarkerMode::Text => EventPropagation::Stop,
            MarkerMode::None => EventPropagation::Propagate,
        }
    }
}

fn now_ts() -> Timestamp {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Timestamp {
        seconds: d.as_secs() as i64,
        nanos: 0,
    }
}

pub fn feature_added_point(
    sender_uid: &str,
    feature_uid: &str,
    lat: f64,
    lon: f64,
    size: f32,
    rgba: Color32,
) -> Envelope {
    let feature = Feature {
        uid: feature_uid.to_string(),
        style: Some(Style {
            rgba: Some(ProtoRgba {
                r: rgba.r() as u32,
                g: rgba.g() as u32,
                b: rgba.b() as u32,
                a: rgba.a() as u32,
            }),
            stroke: 0.0,
            size,
            fill: false,
            fill_rgba: None,
        }),
        pos: Some(ProtoPoint { lat, lon }),
        geom: Some(ProtoGeom::Dot(Dot::default())),
    };

    Envelope {
        version: Version::Version1 as i32,
        uid: short!().to_string(),
        ts: Some(now_ts()),
        sender_uid: sender_uid.to_string(),
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                feature: Some(feature),
            })),
        })),
    }
}

pub fn feature_added_pli(
    sender_uid: &str,
    feature_uid: &str,
    lat: f64,
    lon: f64,
    uid: String,
    callsign: String,
) -> Envelope {
    let feature = Feature {
        uid: feature_uid.to_string(),
        style: None,
        pos: Some(ProtoPoint { lat, lon }),
        geom: Some(ProtoGeom::Pli(Pli { uid, callsign })),
    };

    Envelope {
        version: Version::Version1 as i32,
        uid: short!().to_string(),
        ts: Some(now_ts()),
        sender_uid: sender_uid.to_string(),
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                feature: Some(feature),
            })),
        })),
    }
}
