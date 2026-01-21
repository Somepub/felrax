use eframe::egui::{self, Color32};
use galileo::control::{EventPropagation, UserEvent, UserEventHandler};
use galileo::layer::FeatureLayer;
use galileo::layer::feature_layer::Feature as _;
use galileo::symbol::{CirclePointSymbol, SimplePolygonSymbol};
use galileo::{Color, Map};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use galileo_types::geo::impls::GeoPoint2d;
use galileo_types::geo::{Crs, GeoPoint as _, NewGeoPoint as _};
use galileo_types::geometry_type::{CartesianSpace2d, GeoSpace2d};
use galileo_types::impls::{ClosedContour, Polygon};
use parking_lot::RwLock;
use std::sync::Arc;

pub type DotLayer = Arc<RwLock<FeatureLayer<Point2, Point2, CirclePointSymbol, CartesianSpace2d>>>;
pub type RectLayer =
    Arc<RwLock<FeatureLayer<GeoPoint2d, Polygon<GeoPoint2d>, SimplePolygonSymbol, GeoSpace2d>>>;
pub type CircleLayer =
    Arc<RwLock<FeatureLayer<GeoPoint2d, Polygon<GeoPoint2d>, SimplePolygonSymbol, GeoSpace2d>>>;

pub type DrawingModeState = Arc<RwLock<DrawingMode>>;
pub type DrawColorState = Arc<RwLock<egui::Color32>>;
pub type DrawSizeState = Arc<RwLock<f32>>;

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum DrawingMode {
    #[default]
    None,
    Dot,
    Rectangle,
    Circle,
}

impl DrawingMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            DrawingMode::None => "None",
            DrawingMode::Dot => "Dot",
            DrawingMode::Rectangle => "Rectangle",
            DrawingMode::Circle => "Circle",
        }
    }
}

#[derive(Clone)]
pub struct CurrentLayers {
    pub dot: Option<DotLayer>,
    pub rect: Option<RectLayer>,
    pub circle: Option<CircleLayer>,
    pub dot_color: Color32,
    pub dot_size: f32,
    pub rect_color: Color32,
    pub rect_size: f32,
    pub circle_color: Color32,
    pub circle_size: f32,
}

impl Default for CurrentLayers {
    fn default() -> Self {
        Self {
            dot: None,
            rect: None,
            circle: None,
            dot_color: Color32::WHITE,
            dot_size: 8.0,
            rect_color: Color32::WHITE,
            rect_size: 8.0,
            circle_color: Color32::WHITE,
            circle_size: 8.0,
        }
    }
}

pub type CurrentLayersState = Arc<RwLock<CurrentLayers>>;

#[derive(Default, Clone)]
pub struct DrawingInProgress {
    pub first_point: Option<GeoPoint2d>,
}
pub type DrawingInProgressState = Arc<RwLock<DrawingInProgress>>;

pub fn create_click_handler(
    drawing_mode: DrawingModeState,
    draw_color: DrawColorState,
    draw_size: DrawSizeState,
    current_layers: CurrentLayersState,
    drawing_in_progress: DrawingInProgressState,
) -> impl UserEventHandler {
    move |ev: &UserEvent, map: &mut Map| {
        if let UserEvent::Click(_, event) = ev {
            let mode = *drawing_mode.read();
            if mode == DrawingMode::None {
                return EventPropagation::Propagate;
            }

            let Some(position) = map.view().screen_to_map(event.screen_pointer_position) else {
                return EventPropagation::Stop;
            };

            let color = *draw_color.read();
            let size = *draw_size.read();
            let gal_color = Color::rgba(color.r(), color.g(), color.b(), color.a());

            let mut layers = current_layers.write();
            let mut in_progress = drawing_in_progress.write();

            match mode {
                DrawingMode::Dot => {
                    let need_new_layer = layers.dot.is_none()
                        || layers.dot_color != color
                        || layers.dot_size != size;

                    if need_new_layer {
                        let new_layer: DotLayer = Arc::new(RwLock::new(FeatureLayer::new(
                            vec![],
                            CirclePointSymbol::new(gal_color, size as f64),
                            Crs::EPSG3857,
                        )));
                        map.add_layer(new_layer.clone());
                        layers.dot = Some(new_layer);
                        layers.dot_color = color;
                        layers.dot_size = size;
                    }

                    if let Some(ref layer) = layers.dot {
                        let mut l = layer.write();
                        let id = l.features_mut().add(position);
                        l.update_feature(id);
                    }
                }
                DrawingMode::Rectangle => {
                    // TODO:: not working - make it work
                    // Rectangle needs multiple points to define its shape
                    if in_progress.first_point.is_none() {
                        in_progress.first_point = Some(GeoPoint2d::latlon(
                            position.geometry().y(),
                            position.geometry().x(),
                        ));
                        return EventPropagation::Stop;
                    }
                    let start = in_progress.first_point.take().unwrap();
                    let end = position.geometry().clone();

                    let need_new_layer = layers.rect.is_none()
                        || layers.rect_color != color
                        || layers.rect_size != size;

                    if need_new_layer {
                        let new_layer: RectLayer = Arc::new(RwLock::new(FeatureLayer::new(
                            vec![],
                            SimplePolygonSymbol::new(gal_color),
                            Crs::EPSG3857,
                        )));
                        map.add_layer(new_layer.clone());
                        layers.rect = Some(new_layer);
                        layers.rect_color = color;
                        layers.rect_size = size;
                    }

                    let rect_points = vec![
                        GeoPoint2d::latlon(start.lat(), start.lon()),
                        GeoPoint2d::latlon(end.y(), start.lon()),
                        GeoPoint2d::latlon(end.y(), end.x()),
                        GeoPoint2d::latlon(start.lat(), end.x()),
                    ];
                    let contour = ClosedContour::new(rect_points);
                    let polygon = Polygon::new(contour, vec![]);

                    if let Some(ref layer) = layers.rect {
                        let mut l = layer.write();
                        let id = l.features_mut().add(polygon);
                        l.update_feature(id);
                    }
                }

                DrawingMode::Circle => {
                    // TODO:: not working - make it work
                    if in_progress.first_point.is_none() {
                        in_progress.first_point = Some(GeoPoint2d::latlon(
                            position.geometry().y(),
                            position.geometry().x(),
                        ));
                        return EventPropagation::Stop;
                    }
                    let center = in_progress.first_point.take().unwrap();
                    let edge = GeoPoint2d::latlon(position.geometry().y(), position.geometry().x());

                    let radius = ((center.lat() - edge.lat()).powi(2)
                        + (center.lon() - edge.lon()).powi(2))
                    .sqrt();

                    let need_new_layer = layers.circle.is_none()
                        || layers.circle_color != color
                        || layers.circle_size != size;

                    if need_new_layer {
                        let new_layer: CircleLayer = Arc::new(RwLock::new(FeatureLayer::new(
                            vec![],
                            SimplePolygonSymbol::new(gal_color),
                            Crs::EPSG3857,
                        )));
                        map.add_layer(new_layer.clone());
                        layers.circle = Some(new_layer);
                        layers.circle_color = color;
                        layers.circle_size = size;
                    }

                    let n = 32;
                    let mut circle_points = Vec::with_capacity(n);
                    for i in 0..n {
                        let theta = (i as f64) * 2.0 * std::f64::consts::PI / (n as f64);
                        circle_points.push(GeoPoint2d::latlon(
                            center.lat() + radius * theta.cos(),
                            center.lon() + radius * theta.sin(),
                        ));
                    }
                    circle_points.push(circle_points[0].clone());
                    let contour = ClosedContour::new(circle_points);
                    let polygon = Polygon::new(contour, vec![]);

                    if let Some(ref layer) = layers.circle {
                        let mut l = layer.write();
                        let id = l.features_mut().add(polygon);
                        l.update_feature(id);
                    }
                }

                DrawingMode::None => {}
            }

            map.redraw();
            return EventPropagation::Stop;
        }

        EventPropagation::Propagate
    }
}
