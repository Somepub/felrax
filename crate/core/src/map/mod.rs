pub mod chat;
pub mod drawing;
pub mod layer;
pub mod marker;
pub mod milgraphic;
pub mod milsymbol;
pub mod pli;
pub mod self_marker;

use std::sync::Arc;

use eframe::egui::Color32;
use egui::ahash::{HashMap, HashMapExt as _};
use galileo::{
    Color, Map as GalileoMap,
    decoded_image::DecodedImage,
    layer::{FeatureId, feature_layer::Feature as FeatureTrait},
    render::{point_paint::MarkerStyle, render_bundle::RenderBundle},
    symbol::{CirclePointSymbol, SimplePolygonSymbol, Symbol},
};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2, Point3, Size, Vector2},
    geometry::Geom,
    impls::{ClosedContour, Polygon},
};
use parking_lot::RwLock;

use crate::{
    felrax_message::{Feature, StreamAnnounce, WebRtcSignal, feature as proto_feature},
    map::{
        chat::{ChatHandle, ChatState},
        drawing::{DrawMeta, DrawMetaHandle, DrawingInProgressHandle, DrawingMode},
        layer::LayerManager,
        marker::{MarkerMeta, MarkerMetaHandle, MarkerMode, rasterize_svg},
        milgraphic::{GraphicMeta, GraphicMetaHandle},
        pli::{Pli, PliHandle},
        self_marker::{SelfMarker, SelfMarkerRef},
    },
    milsymbol::{MilSymbol, MilSymbolOptions},
    plugin::PluginError,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayerType {
    Draw,
    Marker,
}

#[derive(Clone, Debug)]
pub enum ShapeStyle {
    Point {
        color: Color,
        size: f64,
    },
    Polygon {
        fill: Color,
        outline: Color,
        stroke_width: f64,
    },
    ScreenCircle {
        fill_rgba: [u8; 4],
        radius_px: f32,
        outline: Option<(f32, [u8; 4])>,
        hide_on_overlay: bool,
    },
    ScreenImage {
        image: Arc<DecodedImage>,
        anchor: Vector2<f32>,
        size: Size<u32>,
    },
    WorldImage {
        image: Arc<DecodedImage>,
        /// corners in map coordinates: top-left, top-right, bottom-left, bottom-right
        corners: [Point2; 4],
    },
}

pub type SelectionItemsHandle = Arc<RwLock<HashMap<FeatureId, LayerType>>>;

#[derive(Clone, Debug)]
pub struct ShapeFeature {
    pub geom: Geom<Point2>,
    pub style: ShapeStyle,
}

impl FeatureTrait for ShapeFeature {
    type Geom = Geom<Point2>;
    fn geometry(&self) -> &Self::Geom {
        &self.geom
    }
}

#[derive(Clone, Default)]
pub struct ShapeSymbol;

impl Symbol<ShapeFeature> for ShapeSymbol {
    fn render(
        &self,
        feature: &ShapeFeature,
        geometry: &Geom<Point3>,
        min_resolution: f64,
        bundle: &mut RenderBundle,
    ) {
        match &feature.style {
            ShapeStyle::Point { color, size } => {
                let sym = CirclePointSymbol::new(*color, *size);
                sym.render(feature, geometry, min_resolution, bundle);
            }
            ShapeStyle::Polygon {
                fill,
                outline,
                stroke_width,
            } => {
                let sym = SimplePolygonSymbol::new(*fill)
                    .with_stroke_color(*outline)
                    .with_stroke_width(*stroke_width);
                sym.render(feature, geometry, min_resolution, bundle);
            }
            ShapeStyle::ScreenCircle {
                fill_rgba,
                radius_px,
                outline,
                hide_on_overlay,
            } => {
                let Geom::Point(p) = geometry else {
                    return;
                };

                bundle.add_screen_circle(
                    p,
                    *radius_px,
                    *fill_rgba,
                    *outline,
                    galileo_types::cartesian::Vector2::new(0.0, 0.0),
                    *hide_on_overlay,
                );
            }
            ShapeStyle::ScreenImage {
                image,
                anchor,
                size,
            } => {
                let Geom::Point(p) = geometry else {
                    return;
                };
                bundle.add_marker(
                    p,
                    &MarkerStyle::Image {
                        image: image.clone(),
                        anchor: *anchor,
                        size: Some(*size),
                    },
                );
            }
            ShapeStyle::WorldImage { image, corners } => {
                use galileo::render::ImagePaint;
                log::info!("WorldImage render arm hit");
                let Geom::Point(_) = geometry else {
                    log::warn!("WorldImage geom is not Point, skipping");
                    return;
                };
                bundle.add_image(image.clone(), *corners, ImagePaint { opacity: 255 });
            }
        }
    }
}

pub type SelfPlacedHandle = std::sync::Arc<
    parking_lot::RwLock<std::collections::HashMap<galileo::layer::FeatureId, String>>,
>;

pub fn screen_px_to_symbol_diameter(map: &GalileoMap, desired_px: f32) -> f32 {
    let dpi_scale = map.view().dpi_scale_factor();
    #[allow(unused_mut)]
    let mut diameter = desired_px / dpi_scale;

    // Android devices typically have much higher density so shrink the symbol size
    #[cfg(target_os = "android")]
    {
        const ANDROID_SHRINK: f32 = 0.25;
        diameter *= ANDROID_SHRINK;
    }

    diameter
}

pub fn screen_points_to_symbol_diameter_px(map: &GalileoMap, desired_points: f32) -> f32 {
    let ppp = map.view().dpi_scale_factor();

    desired_points * ppp
}

impl TryFrom<(Feature, &GalileoMap)> for ShapeFeature {
    type Error = PluginError;

    fn try_from((f, map): (Feature, &GalileoMap)) -> Result<Self, PluginError> {
        let style_msg = f.style.unwrap_or_default();
        let rgba_msg = style_msg.rgba.unwrap_or_default();

        match f.geom.ok_or(PluginError::MissingGeom)? {
            proto_feature::Geom::Dot(_p) => {
                let env_pos = f.pos.ok_or(PluginError::MissingPos)?;
                let pos = Point2::new(env_pos.lat, env_pos.lon);
                let size = screen_px_to_symbol_diameter(map, style_msg.size.max(1.0));

                Ok(ShapeFeature {
                    geom: Geom::Point(pos),
                    style: ShapeStyle::Point {
                        color: Color::rgba(
                            rgba_msg.r as u8,
                            rgba_msg.g as u8,
                            rgba_msg.b as u8,
                            rgba_msg.a as u8,
                        ),
                        size: size as f64,
                    },
                })
            }

            proto_feature::Geom::Rectangle(r) => {
                let env_pos = f.pos.ok_or(PluginError::MissingPos)?;
                let center = Point2::new(env_pos.lat, env_pos.lon);

                let half_w = (r.width_m as f64) * 0.5;
                let half_h = (r.height_m as f64) * 0.5;

                let p1 = Point2::new(center.x() - half_w, center.y() - half_h);
                let p2 = Point2::new(center.x() - half_w, center.y() + half_h);
                let p3 = Point2::new(center.x() + half_w, center.y() + half_h);
                let p4 = Point2::new(center.x() + half_w, center.y() - half_h);

                let contour = ClosedContour::new(vec![p1, p2, p3, p4, p1]);
                let poly = Polygon::new(contour, vec![]);

                let fill_msg = style_msg.fill_rgba.unwrap_or_default();
                let outline = Color::rgba(
                    rgba_msg.r as u8,
                    rgba_msg.g as u8,
                    rgba_msg.b as u8,
                    rgba_msg.a as u8,
                );

                Ok(ShapeFeature {
                    geom: Geom::Polygon(poly),
                    style: ShapeStyle::Polygon {
                        fill: if style_msg.fill {
                            Color::rgba(
                                fill_msg.r as u8,
                                fill_msg.g as u8,
                                fill_msg.b as u8,
                                fill_msg.a as u8,
                            )
                        } else {
                            Color::rgba(outline.r(), outline.g(), outline.b(), 20)
                        },
                        outline,
                        stroke_width: style_msg.stroke.max(1.0) as f64,
                    },
                })
            }

            proto_feature::Geom::Circle(c) => {
                let env_pos = f.pos.ok_or(PluginError::MissingPos)?;
                let center = Point2::new(env_pos.lat, env_pos.lon);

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

                let fill_msg = style_msg.fill_rgba.unwrap_or_default();
                let outline = Color::rgba(
                    rgba_msg.r as u8,
                    rgba_msg.g as u8,
                    rgba_msg.b as u8,
                    rgba_msg.a as u8,
                );

                Ok(ShapeFeature {
                    geom: Geom::Polygon(poly),
                    style: ShapeStyle::Polygon {
                        fill: if style_msg.fill {
                            Color::rgba(
                                fill_msg.r as u8,
                                fill_msg.g as u8,
                                fill_msg.b as u8,
                                fill_msg.a as u8,
                            )
                        } else {
                            Color::rgba(outline.r(), outline.g(), outline.b(), 20)
                        },
                        outline,
                        stroke_width: style_msg.stroke.max(1.0) as f64,
                    },
                })
            }

            proto_feature::Geom::Milsymbol(ms) => {
                log::debug!("milsym recv1: sidc={}", ms.sidc);
                let env_pos = f.pos.ok_or(PluginError::MissingPos)?;
                let pos = Point2::new(env_pos.lat, env_pos.lon);

                let size_px =
                    screen_points_to_symbol_diameter_px(map, style_msg.size.max(1.0)) as f64;

                let opts = MilSymbolOptions {
                    size: size_px as f64,
                    ..Default::default()
                };
                let sym = MilSymbol::with_options(&ms.sidc, opts);

                let w = sym.width().ceil() as u32;
                let h = sym.height().ceil() as u32;
                log::debug!("milsym recv2: w={} h={}", w, h);

                if w == 0 || h == 0 {
                    return Err(PluginError::MissingSymbol.into());
                }

                let image = rasterize_svg(sym.as_svg(), w, h).ok_or_else(|| {
                    log::error!(
                        "milsym recv: rasterize_svg FAILED for sidc={} w={} h={}",
                        ms.sidc,
                        w,
                        h
                    );
                    PluginError::InvalidSymbol.into()
                })?;

                log::debug!(
                    "milsym recv: rasterize OK, anchor=({},{})",
                    sym.anchor().0,
                    sym.anchor().1
                );

                let (ax, ay) = sym.anchor();
                let anchor_x = ax as f32 / w as f32;
                let anchor_y = ay as f32 / h as f32;

                Ok(ShapeFeature {
                    geom: Geom::Point(pos),
                    style: ShapeStyle::ScreenImage {
                        image,
                        anchor: Vector2::new(anchor_x, anchor_y),
                        size: Size::new(w, h),
                    },
                })
            }

            proto_feature::Geom::Text(_t) => todo!("text geom not supported"),
            _ => todo!("unsupported geom type"),
        }
    }
}

pub struct Map {
    pub draw_meta: DrawMetaHandle,
    pub marker_meta: MarkerMetaHandle,
    pub graphic_meta: GraphicMetaHandle,
    pub drawing_in_progress: DrawingInProgressHandle,
    pub layer_manager: LayerManager,
    pub self_marker: SelfMarkerRef,
    pub selection_items: SelectionItemsHandle,
    pub pli: PliHandle,
    pub chat: ChatHandle,
    pub active_streams: HashMap<String, StreamAnnounce>,
    pub pending_iroh_signals: Vec<WebRtcSignal>,
}

pub type OverlayHandle = Arc<RwLock<Map>>;

impl Map {
    pub fn new() -> Self {
        let drawing_mode: DrawingMode = Default::default();
        let draw_color: Color32 = Color32::WHITE;
        let draw_fill: bool = false;
        let drawing_in_progress: DrawingInProgressHandle =
            Arc::new(RwLock::new(Default::default()));

        let draw_meta = DrawMeta {
            mode: drawing_mode,
            color: draw_color,
            fill: draw_fill,
        };

        let layer_manager = LayerManager::new();

        let marker_mode: MarkerMode = Default::default();
        let marker_color: Color32 = Color32::WHITE;

        let marker_meta = MarkerMeta {
            mode: marker_mode,
            color: marker_color,
            sidc: Some(String::from("SFGP------*****")),
            milsymbol_builder: Some(Default::default()),
        };

        let graphic_meta = GraphicMeta::new();

        let self_marker = Arc::new(RwLock::new(SelfMarker::new()));
        let pli = Arc::new(RwLock::new(Pli::new()));

        let chat = Arc::new(RwLock::new(ChatState::default()));

        Self {
            draw_meta: Arc::new(RwLock::new(draw_meta)),
            marker_meta: Arc::new(RwLock::new(marker_meta)),
            graphic_meta: Arc::new(RwLock::new(graphic_meta)),
            drawing_in_progress,
            layer_manager,
            self_marker,
            selection_items: Arc::new(RwLock::new(HashMap::new())),
            pli,
            chat,
            active_streams: HashMap::new(),
            pending_iroh_signals: Vec::new(),
        }
    }

    pub fn init_self_marker_layer(&mut self, map: &mut GalileoMap) {
        self.self_marker
            .write()
            .init_layer(map, &self.layer_manager);
    }

    pub fn init_pli_layer(&mut self, map: &mut GalileoMap) {
        self.pli.write().init_layer(map, &self.layer_manager);
    }

    pub fn add_shape(
        layer_manager: &LayerManager,
        map: &mut GalileoMap,
        kind: LayerType,
        feature: ShapeFeature,
    ) -> FeatureId {
        let layer = match kind {
            LayerType::Marker => layer_manager.set_marker_layer(map),
            LayerType::Draw => layer_manager.set_draw_layer(map),
        };

        let id = {
            let mut l = layer.write();
            l.features_mut().add(feature)
        };

        layer.read().update_feature(id);
        id
    }

    pub fn remove_shape(
        layer_manager: &LayerManager,
        map: &mut GalileoMap,
        kind: LayerType,
        id: FeatureId,
    ) {
        let layer = match kind {
            LayerType::Marker => layer_manager.set_marker_layer(map),
            LayerType::Draw => layer_manager.set_draw_layer(map),
        };

        let mut l = layer.write();
        l.features_mut().remove(id);
        map.redraw();
    }
}
