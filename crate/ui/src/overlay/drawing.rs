use eframe::egui::Color32;
use galileo::control::{EventPropagation, UserEvent, UserEventHandler};
use galileo::layer::FeatureId;
use galileo::{Color, Map};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use galileo_types::geometry::Geom;
use galileo_types::impls::{ClosedContour, Polygon};
use parking_lot::RwLock;
use std::sync::Arc;

use crate::overlay::layer::LayerManager;
use crate::overlay::{OverlayHandle, ShapeFeature, ShapeStyle, screen_px_to_symbol_diameter};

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

                    let marker_size = screen_px_to_symbol_diameter(map, 7.0);
                    let marker_color = Color::rgba(255, 255, 255, 220);

                    let temp_dot_id = {
                        let mut l = layer.write();
                        l.features_mut().add(ShapeFeature {
                            geom: Geom::Point(position),
                            style: ShapeStyle::Point {
                                color: marker_color,
                                size: marker_size as f64,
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

                map.redraw();

                EventPropagation::Stop
            }

            DrawingMode::Circle => {
                if in_progress.first_point.is_none() {
                    in_progress.first_point = Some(position);

                    let marker_size = screen_px_to_symbol_diameter(map, 7.0);
                    let marker_color = Color::rgba(255, 255, 255, 220);

                    let temp_dot_id = {
                        let mut l = layer.write();
                        l.features_mut().add(ShapeFeature {
                            geom: Geom::Point(position),
                            style: ShapeStyle::Point {
                                color: marker_color,
                                size: marker_size as f64,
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

                map.redraw();

                EventPropagation::Stop
            }

            DrawingMode::None => EventPropagation::Propagate,
        }
    }
}

pub fn update_draw_outline(overlay_state: &OverlayHandle, resolution: f64) -> bool {
    let threshold = 0.8;
    let outline_on = resolution > threshold;

    let self_marker = {
        let overlay = overlay_state.read();
        overlay.self_marker.clone()
    };

    self_marker.write().set_outline_enabled(outline_on)
}
