use std::sync::Arc;

use galileo::{
    Map,
    layer::{FeatureLayer, feature_layer::FeatureLayerOptions},
};
use galileo_types::{cartesian::Point2, geo::Crs, geometry_type::CartesianSpace2d};
use parking_lot::RwLock;

use crate::map::renderer::{
    pli::PliRenderFeature,
    self_marker::SelfMarkerFeature,
    shape::{ShapeFeature, ShapeSymbol},
    symbols::{arrow_point::ArrowPointSymbol, pli_point::PliArrowSymbol},
};

pub type DrawLayer = Arc<RwLock<FeatureLayer<Point2, ShapeFeature, ShapeSymbol, CartesianSpace2d>>>;

pub type MarkerLayer =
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
    pub self_marker: Option<SelfMarkerLayer>,
    pub pli: Option<PliLayer>,
    pub preview_layer: Option<PreviewLayer>,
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

    pub fn ensure_draw_layer(&self, map: &mut Map) -> DrawLayer {
        if let Some(layer) = self.layers.read().draw.clone() {
            return layer;
        }

        let opts = FeatureLayerOptions {
            sort_by_depth: false,
            buffer_size_limit: 25_000_000,
            use_antialiasing: true,
        };

        let layer = Arc::new(RwLock::new(
            FeatureLayer::new(
                Vec::<ShapeFeature>::new(),
                ShapeSymbol::default(),
                Crs::EPSG3857,
            )
            .with_options(opts),
        ));

        map.add_layer(layer.clone());
        self.layers.write().draw = Some(layer.clone());

        layer
    }

    pub fn ensure_preview_layer(&mut self, map: &mut Map) -> PreviewLayer {
        if let Some(layer) = self.layers.read().preview_layer.clone() {
            return layer;
        }

        let layer = Arc::new(RwLock::new(FeatureLayer::new(
            Vec::<ShapeFeature>::new(),
            ShapeSymbol::default(),
            Crs::EPSG3857,
        )));

        map.add_layer(layer.clone());

        self.layers.write().preview_layer = Some(layer.clone());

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
            FeatureLayer::new(
                Vec::<ShapeFeature>::new(),
                ShapeSymbol::default(),
                Crs::EPSG3857,
            )
            .with_options(opts),
        ));

        map.add_layer(layer.clone());
        self.layers.write().marker = Some(layer.clone());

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

        map.add_layer(layer.clone());
        self.layers.write().self_marker = Some(layer.clone());

        layer
    }

    pub fn ensure_pli_layer(&self, map: &mut Map, symbol: PliArrowSymbol) -> PliLayer {
        if let Some(layer) = self.layers.read().pli.clone() {
            return layer;
        }

        let layer = Arc::new(RwLock::new(FeatureLayer::new(
            Vec::<PliRenderFeature>::new(),
            symbol,
            Crs::EPSG3857,
        )));

        map.add_layer(layer.clone());
        self.layers.write().pli = Some(layer.clone());

        layer
    }

    pub fn get_draw_layer(&self) -> Option<DrawLayer> {
        self.layers.read().draw.clone()
    }

    pub fn get_marker_layer(&self) -> Option<MarkerLayer> {
        self.layers.read().marker.clone()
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
