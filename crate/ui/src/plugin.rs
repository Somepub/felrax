use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use galileo::layer::FeatureId;
use galileo::{Color, Map};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use galileo_types::geometry::Geom;
use galileo_types::impls::{ClosedContour, Polygon};
use prost_types::Timestamp;

use felrax_core::felrax_message::{
    Envelope, Event, FeatureAdded, FeatureRemoved, Version, command, envelope, event, feature,
};

use crate::overlay::layer::LayerManager;
use crate::overlay::ops::{add_shape, remove_shape};
use crate::overlay::{LayerType, ShapeFeature, ShapeStyle, screen_px_to_symbol_diameter};

#[derive(Default)]
pub struct PluginFeatureIndex {
    by_uid: HashMap<String, (LayerType, FeatureId)>,
}

pub fn apply_plugin_command(
    layer_manager: &LayerManager,
    map: &mut Map,
    index: &mut PluginFeatureIndex,
    env: Envelope,
) -> Option<Envelope> {
    let uid = env.uid.clone();

    let Some(envelope::Body::Command(cmd)) = env.body else {
        return None;
    };

    match cmd.cmd {
        Some(command::Cmd::AddFeature(add)) => {
            let feature_msg = add.feature?;
            let (kind, shape) = shape_from_proto(map, feature_msg.clone())?;

            if let Some((old_kind, old_id)) = index.by_uid.remove(&feature_msg.uid) {
                remove_shape(layer_manager, map, old_kind, old_id);
            }

            let id = add_shape(layer_manager, map, kind, shape);
            index.by_uid.insert(feature_msg.uid.clone(), (kind, id));

            Some(event_envelope_feature_added(&uid, feature_msg))
        }

        Some(command::Cmd::RemoveFeature(rem)) => {
            let Some((kind, id)) = index.by_uid.remove(&rem.uid) else {
                return None;
            };
            remove_shape(layer_manager, map, kind, id);
            Some(event_envelope_feature_removed(&uid, rem.uid))
        }

        None => None,
    }
}

fn shape_from_proto(
    map: &Map,
    f: felrax_core::felrax_message::Feature,
) -> Option<(LayerType, ShapeFeature)> {
    let style = f.style.unwrap_or_default();
    let color = f.style.unwrap().rgba.unwrap();

    match f.geom? {
        feature::Geom::Dot(p) => {
            let pos = latlon_to_epsg3857(f.pos.unwrap().lat, f.pos.unwrap().lon);
            let size = screen_px_to_symbol_diameter(map, style.size.max(1.0));

            Some((
                LayerType::Marker,
                ShapeFeature {
                    geom: Geom::Point(pos),
                    style: ShapeStyle::Point {
                        color: Color::rgba(
                            color.r as u8,
                            color.g as u8,
                            color.b as u8,
                            color.a as u8,
                        ),
                        size: size as f64,
                    },
                },
            ))
        }

        feature::Geom::Rectangle(r) => {
            let center_ll = f.pos?;
            let center = latlon_to_epsg3857(center_ll.lat, center_ll.lon);

            let half_w = (r.width_m as f64) * 0.5;
            let half_h = (r.height_m as f64) * 0.5;

            let p1 = Point2::new(center.x() - half_w, center.y() - half_h);
            let p2 = Point2::new(center.x() - half_w, center.y() + half_h);
            let p3 = Point2::new(center.x() + half_w, center.y() + half_h);
            let p4 = Point2::new(center.x() + half_w, center.y() - half_h);

            let contour = ClosedContour::new(vec![p1, p2, p3, p4, p1]);
            let poly = Polygon::new(contour, vec![]);

            let fill = f.style.unwrap().fill_rgba.unwrap();
            let outline = Color::rgba(color.r as u8, color.g as u8, color.b as u8, color.a as u8);

            Some((
                LayerType::Draw,
                ShapeFeature {
                    geom: Geom::Polygon(poly),
                    style: ShapeStyle::Polygon {
                        fill: if style.fill {
                            Color::rgba(fill.r as u8, fill.g as u8, fill.b as u8, fill.a as u8)
                        } else {
                            Color::rgba(outline.r(), outline.g(), outline.b(), 20)
                        },
                        outline,
                        stroke_width: style.stroke.max(1.0) as f64,
                    },
                },
            ))
        }

        feature::Geom::Circle(c) => {
            let center_ll = f.pos?;
            let center = latlon_to_epsg3857(center_ll.lat, center_ll.lon);

            let radius = c.radius_m as f64;
            let n = 64usize;
            let mut pts = Vec::with_capacity(n + 1);
            for i in 0..n {
                let t = (i as f64) * 2.0 * std::f64::consts::PI / (n as f64);
                pts.push(Point2::new(
                    center.x() + radius * t.cos(),
                    center.y() + radius * t.sin(),
                ));
            }
            if let Some(first) = pts.first().copied() {
                pts.push(first);
            }

            let contour = ClosedContour::new(pts);
            let poly = Polygon::new(contour, vec![]);

            let fill = f.style.unwrap().fill_rgba.unwrap();
            let outline = Color::rgba(color.r as u8, color.g as u8, color.b as u8, color.a as u8);

            Some((
                LayerType::Draw,
                ShapeFeature {
                    geom: Geom::Polygon(poly),
                    style: ShapeStyle::Polygon {
                        fill: if style.fill {
                            Color::rgba(fill.r as u8, fill.g as u8, fill.b as u8, fill.a as u8)
                        } else {
                            Color::rgba(outline.r(), outline.g(), outline.b(), 20)
                        },
                        outline,
                        stroke_width: style.stroke.max(1.0) as f64,
                    },
                },
            ))
        }

        feature::Geom::Text(_t) => None,
    }
}

fn color_from_rgba_u32(rgba: u32) -> Color {
    let r = ((rgba >> 24) & 0xff) as u8;
    let g = ((rgba >> 16) & 0xff) as u8;
    let b = ((rgba >> 8) & 0xff) as u8;
    let a = (rgba & 0xff) as u8;
    Color::rgba(r, g, b, a)
}

fn latlon_to_epsg3857(lat: f64, lon: f64) -> Point2 {
    let x = lon * 20037508.34 / 180.0;
    let y = ((90.0 + lat) * std::f64::consts::PI / 360.0).tan().ln() * 20037508.34
        / std::f64::consts::PI;
    Point2::new(x, y)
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

fn event_envelope_feature_added(
    req_uid: &str,
    f: felrax_core::felrax_message::Feature,
) -> Envelope {
    Envelope {
        version: Version::Version1 as i32,
        uid: format!("evt:{req_uid}"),
        ts: Some(now_ts()),
        sender_uid: "host".to_string(),
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureAdded(FeatureAdded { feature: Some(f) })),
        })),
    }
}

fn event_envelope_feature_removed(req_uid: &str, uid: String) -> Envelope {
    Envelope {
        version: Version::Version1 as i32,
        uid: format!("evt:{req_uid}"),
        ts: Some(now_ts()),
        sender_uid: "host".to_string(),
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureRemoved(FeatureRemoved { uid })),
        })),
    }
}
