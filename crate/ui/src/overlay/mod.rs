pub mod chat;
pub mod drawing;
pub mod layer;
pub mod marker;
pub mod milgraphic;
pub mod pli;
pub mod selection;
pub mod self_marker;

use std::sync::Arc;

use eframe::egui::{
    Color32,
    ahash::{HashMap, HashMapExt as _},
};
use galileo::{
    Color, Map,
    decoded_image::DecodedImage,
    layer::{FeatureId, feature_layer::Feature},
    render::{
        point_paint::MarkerStyle,
        render_bundle::RenderBundle,
        text::{FontStyle, FontWeight, HorizontalAlignment, TextStyle, VerticalAlignment},
    },
    symbol::{CirclePointSymbol, SimplePolygonSymbol, Symbol},
};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2, Point3, Size, Vector2},
    geometry::Geom,
};
use parking_lot::RwLock;

use crate::{
    DrawingInProgressHandle, DrawingMode,
    overlay::{
        chat::{ChatHandle, ChatState},
        drawing::{DrawMeta, DrawMetaHandle},
        layer::LayerManager,
        marker::{MarkerMeta, MarkerMetaHandle, MarkerMode},
        milgraphic::{GraphicMeta, GraphicMetaHandle},
        pli::{Pli, PliHandle},
        selection::SelectionItemsHandle,
        self_marker::{SelfMarker, SelfMarkerRef},
    },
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

#[derive(Clone, Debug)]
pub struct ShapeFeature {
    pub geom: Geom<Point2>,
    pub style: ShapeStyle,
}

impl Feature for ShapeFeature {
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

pub fn screen_px_to_symbol_diameter(map: &Map, desired_px: f32) -> f32 {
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

pub fn screen_points_to_symbol_diameter_px(map: &Map, desired_points: f32) -> f32 {
    let ppp = map.view().dpi_scale_factor();

    desired_points * ppp
}

pub struct Overlay {
    pub draw_meta: DrawMetaHandle,
    pub marker_meta: MarkerMetaHandle,
    pub graphic_meta: GraphicMetaHandle,
    pub drawing_in_progress: DrawingInProgressHandle,
    pub layer_manager: LayerManager,
    pub self_marker: SelfMarkerRef,
    pub selection_items: SelectionItemsHandle,
    pub pli: PliHandle,
    pub chat: ChatHandle,
}

pub type OverlayHandle = Arc<RwLock<Overlay>>;

impl Overlay {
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
        }
    }

    pub fn init_self_marker_layer(&mut self, map: &mut galileo::Map) {
        self.self_marker
            .write()
            .init_layer(map, &self.layer_manager);
    }

    pub fn init_pli_layer(&mut self, map: &mut galileo::Map) {
        self.pli
            .write()
            .init_layer(map, &self.layer_manager, self.chat.clone());
    }

    pub fn add_shape(
        layer_manager: &LayerManager,
        map: &mut Map,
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
        map: &mut Map,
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

    pub fn render_chat_window(&self, bundle: &mut RenderBundle, map: &Map) {
        let chat_read = self.chat.read();
        let Some(uid) = &chat_read.active_uid else {
            return;
        };

        let pli_read = self.pli.read();
        let Some(layer) = &pli_read.layer else { return };
        let Some(feature_id) = pli_read.features.get(uid) else {
            return;
        };

        let layer_read = layer.read();
        let Some(feature) = layer_read.features().get(*feature_id) else {
            return;
        };

        let Geom::Point(p2) = feature.geom else {
            return;
        };

        let p = Point3::new(p2.x(), p2.y(), 0.0);

        let rect_shape = &[(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];

        let offset: Vector2<f32> = Vector2::new(250.0_f32, -200.0_f32);

        bundle.add_screen_shape(
            &p,
            rect_shape,
            420.0,
            [25, 25, 25, 240],
            Some((2.0, [255, 255, 255, 255])),
            offset,
            false,
        );

        let text_style = TextStyle {
            font_family: vec!["Noto Sans".into()],
            font_size: 18.0,
            font_color: Color::WHITE,
            horizontal_alignment: HorizontalAlignment::Left,
            vertical_alignment: VerticalAlignment::Top,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
            outline_width: 0.0,
            outline_color: Color::BLACK,
        };

        bundle.add_label(
            &p,
            "Last reported\n12:43:22\n\nChat window...",
            &text_style,
            Vector2::new(offset.dx() - 190.0_f32, offset.dy() - 90.0_f32),
            false,
            false,
            None,
        );
    }
}
