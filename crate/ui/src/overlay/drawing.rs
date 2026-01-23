use eframe::egui::Color32;
use galileo::control::{EventPropagation, UserEvent, UserEventHandler};
use galileo::layer::FeatureLayer;
use galileo::layer::feature_layer::Feature as _;
use galileo::render::text::{
    FontStyle, FontWeight, HorizontalAlignment, TextStyle, VerticalAlignment,
};
use galileo::symbol::{CirclePointSymbol, SimplePolygonSymbol};
use galileo::{Color, Map};
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use galileo_types::geo::impls::GeoPoint2d;
use galileo_types::geo::{Crs, GeoPoint as _, NewGeoPoint as _};
use galileo_types::geometry_type::{CartesianSpace2d, GeoSpace2d};
use galileo_types::impls::{ClosedContour, Polygon};
use log::debug;
use parking_lot::RwLock;
use std::sync::Arc;

use crate::symbols::text::{PendingTextLabelState, TextPoint, TextSymbol};

pub type DotLayer = Arc<RwLock<FeatureLayer<Point2, Point2, CirclePointSymbol, CartesianSpace2d>>>;
pub type RectLayer =
    Arc<RwLock<FeatureLayer<GeoPoint2d, Polygon<GeoPoint2d>, SimplePolygonSymbol, GeoSpace2d>>>;
pub type CircleLayer =
    Arc<RwLock<FeatureLayer<GeoPoint2d, Polygon<GeoPoint2d>, SimplePolygonSymbol, GeoSpace2d>>>;
pub type TempMarkerLayer =
    Arc<RwLock<FeatureLayer<GeoPoint2d, GeoPoint2d, CirclePointSymbol, GeoSpace2d>>>;
pub type TextLayer = Arc<RwLock<FeatureLayer<GeoPoint2d, TextPoint, TextSymbol, GeoSpace2d>>>;

pub type DrawingModeState = Arc<RwLock<DrawingMode>>;
pub type DrawColorState = Arc<RwLock<Color32>>;
pub type DrawSizeState = Arc<RwLock<f32>>;
pub type DrawFillState = Arc<RwLock<bool>>;
pub type TempMarkerLayerState = Arc<RwLock<Option<TempMarkerLayer>>>;
pub type TextLayerState = Arc<RwLock<Option<TextLayer>>>;

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum DrawingMode {
    #[default]
    None,
    Dot,
    Rectangle,
    Circle,
    Text,
}

impl DrawingMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            DrawingMode::None => "None",
            DrawingMode::Dot => "Dot",
            DrawingMode::Rectangle => "Rectangle",
            DrawingMode::Circle => "Circle",
            DrawingMode::Text => "Text",
        }
    }
}

#[derive(Clone)]
pub struct CurrentLayers {
    pub dot: Option<DotLayer>,
    pub rect: Option<RectLayer>,
    pub circle: Option<CircleLayer>,
    pub text: Option<TextLayer>,
    pub dot_color: Color32,
    pub dot_size: f32,
    pub rect_color: Color32,
    pub rect_size: f32,
    pub circle_color: Color32,
    pub circle_size: f32,
    pub text_color: Color32,
    pub text_size: f32,
    pub fill_enabled: bool,
}

impl Default for CurrentLayers {
    fn default() -> Self {
        Self {
            dot: None,
            rect: None,
            circle: None,
            text: None,
            dot_color: Color32::WHITE,
            dot_size: 8.0,
            rect_color: Color32::WHITE,
            rect_size: 8.0,
            circle_color: Color32::WHITE,
            circle_size: 8.0,
            text_color: Color32::WHITE,
            text_size: 8.0,
            fill_enabled: false,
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
    drawing_fill: DrawFillState,
    temp_marker_layer: TempMarkerLayerState,
    text_layer: TextLayerState,
    pending_text_label: PendingTextLabelState,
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
            let mut temp_marker_layer = temp_marker_layer.write();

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
                    // TODO:: refactor
                    if in_progress.first_point.is_none() {
                        let (lat, lon) =
                            epsg3857_to_latlon(position.geometry().x(), position.geometry().y());
                        in_progress.first_point = Some(GeoPoint2d::latlon(lat, lon));
                        let first_point = GeoPoint2d::latlon(lat, lon);
                        let marker_size = if cfg!(target_os = "android") {
                            0.5
                        } else {
                            7.0
                        };
                        let marker_symbol = CirclePointSymbol::new(Color::WHITE, marker_size);
                        let marker_layer = Arc::new(RwLock::new(FeatureLayer::new(
                            vec![first_point],
                            marker_symbol,
                            Crs::EPSG3857,
                        )));
                        map.add_layer(marker_layer.clone());
                        *temp_marker_layer = Some(marker_layer);
                        return EventPropagation::Stop;
                    }
                    let start = in_progress.first_point.take().unwrap();
                    let (end_lat, end_lon) =
                        epsg3857_to_latlon(position.geometry().x(), position.geometry().y());

                    let fill_enabled = *drawing_fill.read();
                    let fill_color = if fill_enabled {
                        gal_color
                    } else {
                        Color::rgba(255, 255, 255, 10)
                    };
                    let outline_color = gal_color;

                    let need_new_layer = layers.circle.is_none()
                        || layers.rect_color != color
                        || layers.rect_size != size
                        || layers.fill_enabled != fill_enabled;

                    if need_new_layer {
                        let new_layer: RectLayer = Arc::new(RwLock::new(FeatureLayer::new(
                            vec![],
                            SimplePolygonSymbol::new(fill_color)
                                .with_stroke_color(outline_color)
                                .with_stroke_width(2.0),
                            Crs::EPSG3857,
                        )));
                        map.add_layer(new_layer.clone());
                        layers.rect = Some(new_layer);
                        layers.rect_color = color;
                        layers.rect_size = size;
                    }

                    let rect_points = vec![
                        GeoPoint2d::latlon(start.lat(), start.lon()),
                        GeoPoint2d::latlon(end_lat, start.lon()),
                        GeoPoint2d::latlon(end_lat, end_lon),
                        GeoPoint2d::latlon(start.lat(), end_lon),
                        GeoPoint2d::latlon(start.lat(), start.lon()), // close the rectangle
                    ];
                    let contour = ClosedContour::new(rect_points);
                    let polygon = Polygon::new(contour, vec![]);

                    if let Some(ref layer) = layers.rect {
                        let mut l = layer.write();
                        let id = l.features_mut().add(polygon);
                        l.update_feature(id);
                    }

                    let mut marker_layer = temp_marker_layer.take();
                    let layers = map.layers_mut();
                    let index = layers.iter().position(|layer| {
                        // No idea how to do this without downcasting
                        layer
                            .as_any()
                            .downcast_ref::<Arc<
                                RwLock<
                                    FeatureLayer<
                                        GeoPoint2d,
                                        GeoPoint2d,
                                        CirclePointSymbol,
                                        GeoSpace2d,
                                    >,
                                >,
                            >>()
                            .map_or(false, |arc_layer| {
                                Arc::ptr_eq(arc_layer, &marker_layer.take().unwrap())
                            })
                    });

                    if let Some(index) = index {
                        layers.remove(index);
                    }
                }

                DrawingMode::Circle => {
                    if in_progress.first_point.is_none() {
                        debug!("First click: setting center at {:?}", position.geometry());
                        in_progress.first_point = Some(GeoPoint2d::latlon(
                            position.geometry().y(),
                            position.geometry().x(),
                        ));
                        let (lat, lon) =
                            epsg3857_to_latlon(position.geometry().x(), position.geometry().y());
                        let first_point = GeoPoint2d::latlon(lat, lon);

                        let marker_size = if cfg!(target_os = "android") {
                            0.5
                        } else {
                            7.0
                        };
                        let marker_symbol = CirclePointSymbol::new(Color::WHITE, marker_size);
                        let marker_layer = Arc::new(RwLock::new(FeatureLayer::new(
                            vec![first_point],
                            marker_symbol,
                            Crs::EPSG3857,
                        )));
                        map.add_layer(marker_layer.clone());
                        *temp_marker_layer = Some(marker_layer);
                        return EventPropagation::Stop;
                    }

                    debug!("Second click: setting center at {:?}", position.geometry());
                    let center = in_progress.first_point.take().unwrap();
                    debug!("Center: {:?}", center);
                    let edge = GeoPoint2d::latlon(position.geometry().y(), position.geometry().x());
                    debug!("Edge: {:?}", edge);

                    let radius = ((center.lat() - edge.lat()).powi(2)
                        + (center.lon() - edge.lon()).powi(2))
                    .sqrt();
                    debug!("Radius: {:?}", radius);
                    let fill_enabled = *drawing_fill.read();
                    let fill_color = if fill_enabled {
                        gal_color
                    } else {
                        Color::rgba(255, 255, 255, 10)
                    };
                    let outline_color = gal_color;

                    let need_new_layer = layers.circle.is_none()
                        || layers.circle_color != color
                        || layers.circle_size != size
                        || layers.fill_enabled != fill_enabled;

                    debug!("Need new layer: {:?}", need_new_layer);
                    debug!("Is fill enabled: {:?}", fill_enabled);
                    debug!("Fill color RGBA: {:?}", gal_color);

                    if need_new_layer {
                        let new_layer: CircleLayer = Arc::new(RwLock::new(FeatureLayer::new(
                            vec![],
                            SimplePolygonSymbol::new(fill_color)
                                .with_stroke_color(outline_color)
                                .with_stroke_width(2.0),
                            Crs::EPSG3857,
                        )));
                        map.add_layer(new_layer.clone());
                        layers.circle = Some(new_layer);
                        layers.circle_color = color;
                        layers.circle_size = size;
                        debug!("New layer created");
                    }

                    let n = 32;
                    let mut circle_points = Vec::with_capacity(n);
                    for i in 0..n {
                        let theta = (i as f64) * 2.0 * std::f64::consts::PI / (n as f64);
                        let (lat, lon) = epsg3857_to_latlon(
                            center.geometry().lon() + radius * theta.cos(),
                            center.geometry().lat() + radius * theta.sin(),
                        );
                        circle_points.push(GeoPoint2d::latlon(lat, lon));
                    }
                    debug!("Circle points generated, {:?}", circle_points);
                    circle_points.push(circle_points[0].clone());
                    let contour = ClosedContour::new(circle_points);
                    debug!("Contour created, {:?}", contour);
                    let polygon = Polygon::new(contour, vec![]);
                    debug!("Polygon created, {:?}", polygon);

                    if let Some(ref layer) = layers.circle {
                        let mut l = layer.write();
                        let id = l.features_mut().add(polygon);
                        l.update_feature(id);
                        debug!("Circle added to layer");
                    }

                    let mut marker_layer = temp_marker_layer.take();
                    let layers = map.layers_mut();
                    let index = layers.iter().position(|layer| {
                        // No idea how to do this without downcasting
                        layer
                            .as_any()
                            .downcast_ref::<Arc<
                                RwLock<
                                    FeatureLayer<
                                        GeoPoint2d,
                                        GeoPoint2d,
                                        CirclePointSymbol,
                                        GeoSpace2d,
                                    >,
                                >,
                            >>()
                            .map_or(false, |arc_layer| {
                                Arc::ptr_eq(arc_layer, &marker_layer.take().unwrap())
                            })
                    });

                    if let Some(index) = index {
                        layers.remove(index);
                    }
                }

                DrawingMode::Text => {
                    let mut pending = pending_text_label.write();
                    if pending.ready {
                        if let Some(point) = pending.position.take() {
                            let label = pending.input.clone();
                            debug!("Adding text label: {}", label);

                            let mut layer_guard = text_layer.write();
                            if layer_guard.is_none() {
                                let symbol = TextSymbol {
                                    style: TextStyle {
                                        font_family: vec![
                                            "Noto Sans".to_string(),
                                            "Noto Sans Arabic".to_string(),
                                            "Noto Sans Hebrew".to_string(),
                                            "Noto Sans SC".to_string(),
                                            "Noto Sans KR".to_string(),
                                            "Noto Sans JP".to_string(),
                                        ],
                                        font_size: 32.0,
                                        font_color: Color::BLACK,
                                        horizontal_alignment: HorizontalAlignment::Center,
                                        vertical_alignment: VerticalAlignment::Middle,
                                        weight: FontWeight::NORMAL,
                                        style: FontStyle::Normal,
                                        outline_width: 0.0,
                                        outline_color: Color::WHITE,
                                    },
                                    attach_to_map: false,
                                };

                                debug!("Adding text label: {}", label);

                                let new_layer: TextLayer = Arc::new(RwLock::new(
                                    FeatureLayer::new(vec![], symbol, Crs::EPSG3857),
                                ));
                                debug!("New layer created");
                                map.add_layer(new_layer.clone());
                                *layer_guard = Some(new_layer);
                            }

                            if let Some(ref layer) = *layer_guard {
                                let mut l = layer.write();
                                let id = l.features_mut().add(TextPoint {
                                    position: point,
                                    label,
                                });
                                l.update_feature(id);
                                debug!("Text label added");
                            }
                        }

                        pending.ready = false;
                        pending.input.clear();
                        return EventPropagation::Stop;
                    }

                    let (lat, lon) =
                        epsg3857_to_latlon(position.geometry().x(), position.geometry().y());
                    let point = GeoPoint2d::latlon(lat, lon);
                    pending.position = Some(point);
                    pending.show_input = true;
                    pending.input.clear();
                    debug!("Popup shown {:?}", point);
                    return EventPropagation::Stop;
                }

                DrawingMode::None => {}
            }

            in_progress.first_point = None;
            map.redraw();
            return EventPropagation::Stop;
        }

        EventPropagation::Propagate
    }
}

fn epsg3857_to_latlon(x: f64, y: f64) -> (f64, f64) {
    let lon = x * 180.0 / 20037508.34;
    let lat = (y * 180.0 / 20037508.34).to_radians();
    let lat = (2.0 * lat.exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees();
    (lat, lon)
}
