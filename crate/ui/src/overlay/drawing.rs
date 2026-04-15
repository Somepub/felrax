use eframe::egui::Color32;
use felrax_core::device::Device;
use felrax_core::felrax_message::feature::Geom as ProtoGeom;
use felrax_core::felrax_message::{
    Circle as ProtoCircle, Envelope, Event, Feature, FeatureAdded, Point as ProtoPoint,
    Rectangle as ProtoRectangle, Rgba as ProtoRgba, Style, Version, envelope, event,
};
use felrax_core::plugin::bus::PluginBus;
use galileo::control::{EventPropagation, UserEvent, UserEventHandler};
use galileo::layer::FeatureId;
use galileo::{Color, Map};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use galileo_types::geometry::Geom;
use galileo_types::impls::{ClosedContour, Polygon};
use parking_lot::RwLock;
use prost_types::Timestamp;
use short_uuid::short;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::overlay::layer::LayerManager;
use crate::overlay::{ShapeFeature, ShapeStyle, screen_points_to_symbol_diameter_px};

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum DrawingMode {
    #[default]
    None,
    Rectangle,
    Circle,
}

impl DrawingMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            DrawingMode::None => "None",
            DrawingMode::Rectangle => "Rectangle",
            DrawingMode::Circle => "Circle",
        }
    }
}

#[derive(Default, Clone)]
pub struct DrawingInProgress {
    pub first_point: Option<Point2>,
    pub temp_marker_id: Option<FeatureId>,
}
pub type DrawingInProgressHandle = Arc<RwLock<DrawingInProgress>>;

pub struct DrawMeta {
    pub mode: DrawingMode,
    pub color: Color32,
    pub fill: bool,
}

pub type DrawMetaHandle = Arc<RwLock<DrawMeta>>;

pub fn create_draw_handler(
    draw_meta: Arc<RwLock<DrawMeta>>,
    drawing_progress: DrawingInProgressHandle,
    layer_manager: LayerManager,
    plugin_bus: Option<Arc<PluginBus>>,
    device: Device,
) -> impl UserEventHandler {
    move |ev: &UserEvent, map: &mut Map| {
        let UserEvent::Click(_, event) = ev else {
            return EventPropagation::Propagate;
        };

        let draw_meta = draw_meta.read();
        let mode = draw_meta.mode;
        if mode == DrawingMode::None {
            return EventPropagation::Propagate;
        }

        let Some(position) = map.view().screen_to_map(event.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let outline = Color::rgba(
            draw_meta.color.r(),
            draw_meta.color.g(),
            draw_meta.color.b(),
            draw_meta.color.a(),
        );

        let layer = layer_manager.set_draw_layer(map);
        let mut in_progress = drawing_progress.write();

        let fill_enabled = draw_meta.fill;
        let fill = if fill_enabled {
            outline
        } else {
            Color::rgba(outline.r(), outline.g(), outline.b(), 20)
        };

        match mode {
            DrawingMode::Rectangle => {
                // Visualize the rectangle first point
                if in_progress.first_point.is_none() {
                    in_progress.first_point = Some(position);

                    let marker_diameter_px = screen_points_to_symbol_diameter_px(map, 7.0);
                    let marker_radius_px = marker_diameter_px * 0.5;
                    let marker_color = Color::rgba(255, 255, 255, 220);

                    let temp_dot_id = {
                        let mut l = layer.write();
                        l.features_mut().add(ShapeFeature {
                            geom: Geom::Point(position),
                            style: ShapeStyle::ScreenCircle {
                                fill_rgba: [
                                    marker_color.r(),
                                    marker_color.g(),
                                    marker_color.b(),
                                    marker_color.a(),
                                ],
                                radius_px: marker_radius_px,
                                outline: None,
                                hide_on_overlay: false,
                            },
                        })
                    };
                    in_progress.temp_marker_id = Some(temp_dot_id);
                    layer.read().update_feature(temp_dot_id);

                    map.redraw();

                    return EventPropagation::Stop;
                }

                // Remove the temporary marker after second point is set
                if let Some(temp_dot_id) = in_progress.temp_marker_id {
                    let mut curr_layer = layer.write();
                    curr_layer.update_feature(temp_dot_id);
                    curr_layer.features_mut().remove(temp_dot_id);
                    in_progress.temp_marker_id = None;
                }

                let start = in_progress.first_point.take().unwrap();
                let end = position;

                let min_x = start.x().min(end.x());
                let max_x = start.x().max(end.x());
                let min_y = start.y().min(end.y());
                let max_y = start.y().max(end.y());

                // TODO:: Acquire 3 points for the rectangle, atm 2 points is good enough
                let p1 = Point2::new(min_x, min_y);
                let p2 = Point2::new(min_x, max_y);
                let p3 = Point2::new(max_x, max_y);
                let p4 = Point2::new(max_x, min_y);

                let contour = ClosedContour::new(vec![p1, p2, p3, p4, p1]);
                let poly = Polygon::new(contour, vec![]);

                let rectangle_uid = {
                    let mut l = layer.write();
                    l.features_mut().add(ShapeFeature {
                        geom: Geom::Polygon(poly),
                        style: ShapeStyle::Polygon {
                            fill,
                            outline,
                            stroke_width: 2.0,
                        },
                    })
                };

                layer.read().update_feature(rectangle_uid);

                if let Some(ref bus) = plugin_bus {
                    let width_m = (max_x - min_x).abs();
                    let height_m = (max_y - min_y).abs();
                    let center_x = (min_x + max_x) * 0.5;
                    let center_y = (min_y + max_y) * 0.5;

                    let device = bus.device();

                    let groups = device.active_send_groups();
                    if groups.is_empty() {
                        return EventPropagation::Stop;
                    }

                    for group_id in groups {
                        let env = feature_added_rectangle(
                            &device.uid,
                            &rectangle_uid.uuid_string(),
                            center_x,
                            center_y,
                            width_m,
                            height_m,
                            outline,
                            2.0,
                            fill_enabled,
                            fill,
                            group_id,
                        );
                        bus.publish_event(env);
                    }
                }

                map.redraw();

                EventPropagation::Stop
            }

            DrawingMode::Circle => {
                if in_progress.first_point.is_none() {
                    in_progress.first_point = Some(position);

                    let marker_diameter_px = screen_points_to_symbol_diameter_px(map, 7.0);
                    let marker_radius_px = marker_diameter_px * 0.5;
                    let marker_color = Color::rgba(255, 255, 255, 220);

                    let temp_dot_id = {
                        let mut l = layer.write();
                        l.features_mut().add(ShapeFeature {
                            geom: Geom::Point(position),
                            style: ShapeStyle::ScreenCircle {
                                fill_rgba: [
                                    marker_color.r(),
                                    marker_color.g(),
                                    marker_color.b(),
                                    marker_color.a(),
                                ],
                                radius_px: marker_radius_px,
                                outline: None,
                                hide_on_overlay: false,
                            },
                        })
                    };
                    in_progress.temp_marker_id = Some(temp_dot_id);
                    layer.read().update_feature(temp_dot_id);

                    map.redraw();

                    return EventPropagation::Stop;
                }

                if let Some(temp_dot_id) = in_progress.temp_marker_id {
                    let mut curr_layer = layer.write();
                    curr_layer.update_feature(temp_dot_id);
                    curr_layer.features_mut().remove(temp_dot_id);
                    in_progress.temp_marker_id = None;
                }

                let center = in_progress.first_point.take().unwrap();
                let edge = position;
                let dx = edge.x() - center.x();
                let dy = edge.y() - center.y();
                let radius = (dx * dx + dy * dy).sqrt();

                let points_iter = 64usize;
                let mut pts = Vec::with_capacity(points_iter + 1);
                for i in 0..points_iter {
                    let t = (i as f64) * 2.0 * std::f64::consts::PI / (points_iter as f64);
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

                let circle_id = {
                    let mut l = layer.write();
                    l.features_mut().add(ShapeFeature {
                        geom: Geom::Polygon(poly),
                        style: ShapeStyle::Polygon {
                            fill,
                            outline,
                            stroke_width: 2.0,
                        },
                    })
                };

                layer.read().update_feature(circle_id);

                if let Some(ref bus) = plugin_bus {
                    let device = bus.device();

                    let groups = device.active_send_groups();
                    if groups.is_empty() {
                        return EventPropagation::Stop;
                    }

                    for group_id in groups {
                        let env = feature_added_circle(
                            &device.uid,
                            &circle_id.uuid_string(),
                            center.x(),
                            center.y(),
                            radius,
                            outline,
                            2.0,
                            fill_enabled,
                            fill,
                            group_id,
                        );

                        bus.publish_event(env);
                    }
                }

                map.redraw();

                EventPropagation::Stop
            }

            DrawingMode::None => EventPropagation::Propagate,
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

pub fn feature_added_rectangle(
    sender_uid: &str,
    feature_uid: &str,
    lat: f64,
    lon: f64,
    width_m: f64,
    height_m: f64,
    outline: Color,
    stroke: f32,
    fill: bool,
    fill_color: Color,
    group_uid: u32,
) -> Envelope {
    let feature = Feature {
        uid: feature_uid.to_string(),
        style: Some(Style {
            rgba: Some(ProtoRgba {
                r: outline.r() as u32,
                g: outline.g() as u32,
                b: outline.b() as u32,
                a: outline.a() as u32,
            }),
            stroke,
            size: 0.0,
            fill,
            fill_rgba: Some(ProtoRgba {
                r: fill_color.r() as u32,
                g: fill_color.g() as u32,
                b: fill_color.b() as u32,
                a: fill_color.a() as u32,
            }),
        }),
        pos: Some(ProtoPoint { lat, lon }),
        geom: Some(ProtoGeom::Rectangle(ProtoRectangle { width_m, height_m })),
    };

    Envelope {
        version: Version::Version1 as i32,
        uid: short!().to_string(),
        ts: Some(now_ts()),
        sender_uid: sender_uid.to_string(),
        group: group_uid,
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                feature: Some(feature),
            })),
        })),
    }
}

pub fn feature_added_circle(
    sender_uid: &str,
    feature_uid: &str,
    lat: f64,
    lon: f64,
    radius_m: f64,
    outline: Color,
    stroke: f32,
    fill: bool,
    fill_color: Color,
    group_uid: u32,
) -> Envelope {
    let feature = Feature {
        uid: feature_uid.to_string(),
        style: Some(Style {
            rgba: Some(ProtoRgba {
                r: outline.r() as u32,
                g: outline.g() as u32,
                b: outline.b() as u32,
                a: outline.a() as u32,
            }),
            stroke,
            size: 0.0,
            fill,
            fill_rgba: Some(ProtoRgba {
                r: fill_color.r() as u32,
                g: fill_color.g() as u32,
                b: fill_color.b() as u32,
                a: fill_color.a() as u32,
            }),
        }),
        pos: Some(ProtoPoint { lat, lon }),
        geom: Some(ProtoGeom::Circle(ProtoCircle { radius_m })),
    };

    Envelope {
        version: Version::Version1 as i32,
        uid: short!().to_string(),
        ts: Some(now_ts()),
        sender_uid: sender_uid.to_string(),
        group: group_uid,
        body: Some(envelope::Body::Event(Event {
            ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                feature: Some(feature),
            })),
        })),
    }
}
