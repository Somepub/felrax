use std::sync::Arc;

use egui::ahash::HashMap;
use galileo::{
    Color, Map,
    decoded_image::DecodedImage,
    layer::{FeatureId, feature_layer::Feature as FeatureTrait},
    render::{point_paint::MarkerStyle, render_bundle::RenderBundle},
    symbol::{CirclePointSymbol, SimplePolygonSymbol, Symbol},
};
use galileo_types::{
    cartesian::{Point2, Point3, Size, Vector2},
    geometry::Geom,
};
use parking_lot::RwLock;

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
        corners: [Point2; 4],
    },
}

pub type SelectionItemsHandle = Arc<RwLock<HashMap<FeatureId, LayerType>>>;

pub type SelfPlacedHandle = Arc<RwLock<std::collections::HashMap<FeatureId, String>>>;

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
                    Vector2::new(0.0, 0.0),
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

                let Geom::Point(_) = geometry else {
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
