//! Map object layer controls for map renderer.

#![cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]

use crate::map::renderer::{
    pli::PliRenderFeature,
    self_marker::SelfMarkerFeature,
    shape::{ShapeFeature, ShapeSymbol},
    symbols::{arrow_point::ArrowPointSymbol, pli_point::PliArrowSymbol},
};
use galileo::{
    Map, Messenger,
    layer::{FeatureLayer, Layer, feature_layer::FeatureLayerOptions},
};
use galileo_types::{cartesian::Point2, geo::Crs, geometry_type::CartesianSpace2d};
use parking_lot::RwLock;
use std::sync::Arc;

pub type DrawLayer = Arc<RwLock<FeatureLayer<Point2, ShapeFeature, ShapeSymbol, CartesianSpace2d>>>;

pub type MarkerLayer =
    Arc<RwLock<FeatureLayer<Point2, ShapeFeature, ShapeSymbol, CartesianSpace2d>>>;
pub type BackgroundImageLayer =
    Arc<RwLock<FeatureLayer<Point2, ShapeFeature, ShapeSymbol, CartesianSpace2d>>>;

pub type SelfMarkerLayer =
    Arc<RwLock<FeatureLayer<Point2, SelfMarkerFeature, ArrowPointSymbol, CartesianSpace2d>>>;

pub type PliLayer =
    Arc<RwLock<FeatureLayer<Point2, PliRenderFeature, PliArrowSymbol, CartesianSpace2d>>>;

pub type PreviewLayer =
    Arc<RwLock<FeatureLayer<Point2, ShapeFeature, ShapeSymbol, CartesianSpace2d>>>;

#[derive(Default, Clone)]
pub struct Layers {
    pub draw: Option<DrawLayer>,
    pub marker: Option<MarkerLayer>,
    pub background_images: Option<BackgroundImageLayer>,
    pub self_marker: Option<SelfMarkerLayer>,
    pub pli: Option<PliLayer>,
    pub preview_layer: Option<PreviewLayer>,
    messenger: Option<Arc<dyn Messenger>>,
}

const DRAWINGS_BUFFER_SIZE_LIMIT: usize = 64_000;

impl Layers {
    fn assign_messenger(&self, messenger: &Arc<dyn Messenger>) {
        fn assign<L: Layer + 'static>(
            layer: &Option<Arc<RwLock<L>>>,
            messenger: &Arc<dyn Messenger>,
        ) {
            if let Some(layer) = layer {
                layer.write().set_messenger(Arc::clone(messenger));
            }
        }
        assign(&self.draw, messenger);
        assign(&self.marker, messenger);
        assign(&self.background_images, messenger);
        assign(&self.self_marker, messenger);
        assign(&self.pli, messenger);
        assign(&self.preview_layer, messenger);
    }
}

pub type LayersState = Arc<RwLock<Layers>>;

#[derive(Clone, Default)]
pub struct LayerRegistry {
    layers: LayersState,
}

impl LayerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> LayersState {
        self.layers.clone()
    }

    pub fn set_messenger(&self, messenger: Arc<dyn Messenger>) {
        let mut layers = self.layers.write();
        layers.assign_messenger(&messenger);
        layers.messenger = Some(messenger);
    }

    fn add_to_map<L: Layer + 'static>(&self, map: &mut Map, layer: &Arc<RwLock<L>>) {
        if let Some(messenger) = self.layers.read().messenger.clone() {
            layer.write().set_messenger(messenger);
        }
        map.add_layer(Arc::clone(layer));
    }

    pub fn ensure_draw_layer(&self, map: &mut Map) -> DrawLayer {
        if let Some(layer) = self.layers.read().draw.clone() {
            return layer;
        }

        let opts = FeatureLayerOptions {
            sort_by_depth: false,
            buffer_size_limit: DRAWINGS_BUFFER_SIZE_LIMIT,
            use_antialiasing: true,
        };

        let layer = Arc::new(RwLock::new(
            FeatureLayer::new(Vec::<ShapeFeature>::new(), ShapeSymbol, Crs::EPSG3857)
                .with_options(opts),
        ));

        self.add_to_map(map, &layer);
        self.layers.write().draw = Some(layer.clone());
        self.normalize_z_order(map);

        layer
    }

    pub fn ensure_preview_layer(&mut self, map: &mut Map) -> PreviewLayer {
        if let Some(layer) = self.layers.read().preview_layer.clone() {
            return layer;
        }

        let layer = Arc::new(RwLock::new(FeatureLayer::new(
            Vec::<ShapeFeature>::new(),
            ShapeSymbol,
            Crs::EPSG3857,
        )));

        self.add_to_map(map, &layer);

        self.layers.write().preview_layer = Some(layer.clone());
        self.normalize_z_order(map);

        layer
    }

    pub fn ensure_marker_layer(&self, map: &mut Map) -> MarkerLayer {
        if let Some(layer) = self.layers.read().marker.clone() {
            return layer;
        }

        let opts = FeatureLayerOptions {
            sort_by_depth: false,
            buffer_size_limit: 5_000_000,
            use_antialiasing: true,
        };

        let layer = Arc::new(RwLock::new(
            FeatureLayer::new(Vec::<ShapeFeature>::new(), ShapeSymbol, Crs::EPSG3857)
                .with_options(opts),
        ));

        self.add_to_map(map, &layer);
        self.layers.write().marker = Some(layer.clone());
        self.normalize_z_order(map);

        layer
    }

    pub fn ensure_background_image_layer(&self, map: &mut Map) -> BackgroundImageLayer {
        if let Some(layer) = self.layers.read().background_images.clone() {
            return layer;
        }

        let opts = FeatureLayerOptions {
            sort_by_depth: false,
            buffer_size_limit: 25_000_000,
            use_antialiasing: true,
        };
        let layer = Arc::new(RwLock::new(
            FeatureLayer::new(Vec::<ShapeFeature>::new(), ShapeSymbol, Crs::EPSG3857)
                .with_options(opts),
        ));
        self.add_to_map(map, &layer);
        self.layers.write().background_images = Some(layer.clone());
        self.normalize_z_order(map);
        layer
    }

    pub fn ensure_self_marker_layer(
        &self,
        map: &mut Map,
        symbol: ArrowPointSymbol,
    ) -> SelfMarkerLayer {
        if let Some(layer) = self.layers.read().self_marker.clone() {
            return layer;
        }

        let layer = Arc::new(RwLock::new(FeatureLayer::new(
            Vec::<SelfMarkerFeature>::new(),
            symbol,
            Crs::EPSG3857,
        )));

        self.add_to_map(map, &layer);
        self.layers.write().self_marker = Some(layer.clone());
        self.normalize_z_order(map);

        layer
    }

    pub fn ensure_pli_layer(&self, map: &mut Map, symbol: PliArrowSymbol) -> PliLayer {
        if let Some(layer) = self.layers.read().pli.clone() {
            return layer;
        }

        let opts = FeatureLayerOptions {
            sort_by_depth: false,
            buffer_size_limit: 1_000_000,
            use_antialiasing: true,
        };

        let feature_layer =
            FeatureLayer::new(Vec::<PliRenderFeature>::new(), symbol, Crs::EPSG3857)
                .with_options(opts);
        let layer = Arc::new(RwLock::new(feature_layer));

        self.add_to_map(map, &layer);
        self.layers.write().pli = Some(layer.clone());
        self.normalize_z_order(map);

        layer
    }

    fn normalize_z_order(&self, map: &mut Map) {
        let known_layers = self.layers.read().clone();
        let indices = map
            .layers()
            .iter()
            .enumerate()
            .filter_map(|(index, layer)| layer_z_rank(layer, &known_layers).map(|_| index))
            .collect::<Vec<_>>();

        for left in 0..indices.len() {
            let Some(right) = (left..indices.len()).min_by_key(|position| {
                layer_z_rank(&map.layers()[indices[*position]], &known_layers).unwrap_or(u8::MAX)
            }) else {
                continue;
            };
            if right != left {
                map.layers_mut().swap(indices[left], indices[right]);
            }
        }
    }

    pub fn get_draw_layer(&self) -> Option<DrawLayer> {
        self.layers.read().draw.clone()
    }

    pub fn get_marker_layer(&self) -> Option<MarkerLayer> {
        self.layers.read().marker.clone()
    }

    pub fn get_background_image_layer(&self) -> Option<BackgroundImageLayer> {
        self.layers.read().background_images.clone()
    }

    pub fn get_self_marker_layer(&self) -> Option<SelfMarkerLayer> {
        self.layers.read().self_marker.clone()
    }

    pub fn get_pli_layer(&self) -> Option<PliLayer> {
        self.layers.read().pli.clone()
    }

    pub fn get_preview_layer(&self) -> Option<PreviewLayer> {
        self.layers.read().preview_layer.clone()
    }

    pub fn get_self_marker_layer_mut(&self) -> Option<SelfMarkerLayer> {
        self.layers.read().self_marker.clone()
    }
}

// Galileo draws equal-depth screen sets in reverse submission order.
// Submit the self arrow first so it is composited last.
fn layer_z_rank(layer: &dyn Layer, known_layers: &Layers) -> Option<u8> {
    if let Some(candidate) = layer.as_any().downcast_ref::<BackgroundImageLayer>()
        && known_layers
            .background_images
            .as_ref()
            .is_some_and(|target| Arc::ptr_eq(candidate, target))
    {
        Some(1)
    } else if let Some(candidate) = layer.as_any().downcast_ref::<SelfMarkerLayer>()
        && known_layers
            .self_marker
            .as_ref()
            .is_some_and(|target| Arc::ptr_eq(candidate, target))
    {
        Some(0)
    } else if let Some(candidate) = layer.as_any().downcast_ref::<PliLayer>()
        && known_layers
            .pli
            .as_ref()
            .is_some_and(|target| Arc::ptr_eq(candidate, target))
    {
        Some(2)
    } else if let Some(candidate) = layer.as_any().downcast_ref::<DrawLayer>()
        && (known_layers
            .draw
            .as_ref()
            .is_some_and(|target| Arc::ptr_eq(candidate, target))
            || known_layers
                .marker
                .as_ref()
                .is_some_and(|target| Arc::ptr_eq(candidate, target)))
    {
        Some(3)
    } else if let Some(candidate) = layer.as_any().downcast_ref::<PreviewLayer>()
        && known_layers
            .preview_layer
            .as_ref()
            .is_some_and(|target| Arc::ptr_eq(candidate, target))
    {
        Some(4)
    } else {
        None
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) async fn test_gpu(
    side: u32,
) -> Option<(
    tokio::sync::MutexGuard<'static, ()>,
    galileo::render::WgpuRenderer,
)> {
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let turn = TURN.lock().await;
    let size = galileo_types::cartesian::Size::new(side, side);
    let gpu = galileo::render::WgpuRenderer::new_with_texture_rt(size).await?;
    Some((turn, gpu))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::renderer::MapRenderer;

    #[test]
    fn self_marker_stays_above_later_object_layers() {
        let view = galileo::MapView::new_projected(&Point2::new(0., 0.), 1.);
        let mut map = Map::new(view, Vec::new(), None);
        let mut renderer = MapRenderer::new();
        renderer.self_marker.init_layer(&mut map, &renderer.layers);
        renderer.layers.ensure_marker_layer(&mut map);
        renderer.layers.ensure_draw_layer(&mut map);
        renderer.pli.init_layer(&mut map, &renderer.layers);
        renderer.layers.ensure_preview_layer(&mut map);
        renderer.layers.ensure_background_image_layer(&mut map);
        assert!(
            map.layers()
                .iter()
                .next()
                .unwrap()
                .as_any()
                .is::<SelfMarkerLayer>()
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn drawings_are_built_over_several_frames_whenever_the_layer_was_created() {
        use crate::map::renderer::{LayerType, ShapeStyle};
        use galileo_types::{cartesian::Size, geometry::Geom};
        use std::sync::atomic::{AtomicBool, Ordering};

        struct Redraw(Arc<AtomicBool>);
        impl Messenger for Redraw {
            fn request_redraw(&self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }

        let Some((_turn, gpu)) = test_gpu(64).await else {
            eprintln!("skipped: no GPU adapter");
            return;
        };
        for layer_comes_first in [true, false] {
            let view = galileo::MapView::new_projected(&Point2::new(0., 0.), 1.)
                .with_size(Size::new(64., 64.));
            let mut map = Map::new(view, Vec::new(), None);
            let mut renderer = MapRenderer::new();
            let asked = Arc::new(AtomicBool::new(false));
            if layer_comes_first {
                renderer.layers.ensure_draw_layer(&mut map);
            }
            renderer.set_messenger(Arc::new(Redraw(asked.clone())));
            for index in 0..1_000 {
                let feature = ShapeFeature {
                    geom: Geom::Point(Point2::new(f64::from(index), 0.)),
                    style: ShapeStyle::Point {
                        color: galileo::Color::RED,
                        diameter_points: 4.,
                    },
                };
                renderer.add_shape(&mut map, LayerType::Draw, feature);
            }

            gpu.render(&map).unwrap();
            assert!(asked.swap(false, Ordering::Relaxed));
            for _ in 0..1_000 {
                gpu.render(&map).unwrap();
                if !asked.swap(false, Ordering::Relaxed) {
                    break;
                }
            }
            gpu.render(&map).unwrap();
            assert!(!asked.load(Ordering::Relaxed));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn self_arrow_pixels_cover_an_overlapping_marker() {
        use crate::map::renderer::{LayerType, ShapeStyle};
        use galileo_types::{cartesian::Size, geometry::Geom};

        let Some((_turn, gpu)) = test_gpu(128).await else {
            eprintln!("No WGPU adapter available for pixel readback");
            return;
        };
        let view = galileo::MapView::new_projected(&Point2::new(0., 0.), 1.)
            .with_size(Size::new(128., 128.));
        let mut map = Map::new(view, Vec::new(), None);
        let mut renderer = MapRenderer::new();
        renderer.self_marker.init_layer(&mut map, &renderer.layers);
        renderer.self_marker.update_position(&map, 0., 0., Some(0.));
        renderer.add_shape(
            &mut map,
            LayerType::Marker,
            ShapeFeature {
                geom: Geom::Point(Point2::new(0., 0.)),
                style: ShapeStyle::ScreenCircle {
                    fill_rgba: [255, 0, 0, 255],
                    radius_px: 40.,
                    outline: None,
                    hide_on_overlay: false,
                },
            },
        );
        gpu.render(&map).unwrap();
        let image = gpu.get_image().await.unwrap();
        let pixel = |x: usize| {
            let offset = (64 * 128 + x) * 4;
            &image[offset..offset + 4]
        };
        let outside = pixel(94);
        assert!(
            outside[0] > 200 && outside[2] < 50,
            "missing red marker: {outside:?}"
        );
        let center = pixel(64);
        assert!(
            center[2] > 200 && center[0] < 70,
            "self arrow obscured: {center:?}"
        );
    }
}
