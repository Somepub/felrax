use std::sync::Arc;

use galileo::{
    Map as GalileoMap,
    layer::{FeatureLayer, feature_layer::FeatureLayerOptions},
};
use galileo_types::{cartesian::Point2, geo::Crs, geometry_type::CartesianSpace2d};
use parking_lot::RwLock;

use crate::map::{
    renderer::{
        pli::PliRenderFeature,
        self_marker::SelfMarkerFeature,
        symbols::{arrow_point::ArrowPointSymbol, pli_point::PliArrowSymbol},
    },
    shape::{ShapeFeature, ShapeSymbol},
};

pub type DrawLayer = Arc<RwLock<FeatureLayer<Point2, ShapeFeature, ShapeSymbol, CartesianSpace2d>>>;

pub type MarkerLayer =
    Arc<RwLock<FeatureLayer<Point2, ShapeFeature, ShapeSymbol, CartesianSpace2d>>>;

pub type SelfMarkerLayer =
    Arc<RwLock<FeatureLayer<Point2, SelfMarkerFeature, ArrowPointSymbol, CartesianSpace2d>>>;

pub type PliLayer =
    Arc<RwLock<FeatureLayer<Point2, PliRenderFeature, PliArrowSymbol, CartesianSpace2d>>>;

#[derive(Default)]
pub struct GalileoLayers {
    pub draw: Option<DrawLayer>,
    pub marker: Option<MarkerLayer>,
    pub self_marker: Option<SelfMarkerLayer>,
    pub pli: Option<PliLayer>,
}

pub type GalileoLayersState = Arc<RwLock<GalileoLayers>>;

#[derive(Clone, Default)]
pub struct LayerRegistry {
    layers: GalileoLayersState,
}

impl LayerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> GalileoLayersState {
        self.layers.clone()
    }

    pub fn ensure_draw_layer(&self, map: &mut GalileoMap) -> DrawLayer {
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

    pub fn ensure_marker_layer(&self, map: &mut GalileoMap) -> MarkerLayer {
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
        map: &mut GalileoMap,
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

    pub fn ensure_pli_layer(&self, map: &mut GalileoMap, symbol: PliArrowSymbol) -> PliLayer {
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

    pub fn set_draw_layer(&self, map: &mut GalileoMap) -> DrawLayer {
        self.ensure_draw_layer(map)
    }

    pub fn set_marker_layer(&self, map: &mut GalileoMap) -> MarkerLayer {
        self.ensure_marker_layer(map)
    }

    pub fn set_self_marker_layer(
        &self,
        map: &mut GalileoMap,
        symbol: ArrowPointSymbol,
    ) -> SelfMarkerLayer {
        self.ensure_self_marker_layer(map, symbol)
    }

    pub fn set_pli_layer(&self, map: &mut GalileoMap, symbol: PliArrowSymbol) -> PliLayer {
        self.ensure_pli_layer(map, symbol)
    }
}
