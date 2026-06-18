use galileo::layer::FeatureLayer;
use galileo::layer::feature_layer::FeatureLayerOptions;
use galileo::{Map, layer::feature_layer::Feature};
use galileo_types::cartesian::Point2;
use galileo_types::geo::Crs;
use galileo_types::geometry::Geom;
use galileo_types::geometry_type::CartesianSpace2d;
use parking_lot::RwLock;
use std::sync::Arc;

use crate::map::{ShapeFeature, ShapeSymbol};
use crate::symbols::arrow_point::ArrowPointSymbol;
use crate::symbols::pli_point::PliArrowSymbol;

// cant use proto type
#[derive(Debug, Clone)]
pub struct PliFeature {
    pub uid: String,
    pub callsign: String,
    pub geom: Geom<Point2>,
    pub stale: bool,
    pub ts: u64,
    pub has_unread: bool,
}

impl Feature for PliFeature {
    type Geom = Geom<Point2>;

    fn geometry(&self) -> &Self::Geom {
        &self.geom
    }
}

pub type DrawLayer = Arc<RwLock<FeatureLayer<Point2, ShapeFeature, ShapeSymbol, CartesianSpace2d>>>;
pub type MarkerLayer =
    Arc<RwLock<FeatureLayer<Point2, ShapeFeature, ShapeSymbol, CartesianSpace2d>>>;
pub type SelfMarkerLayer =
    Arc<RwLock<FeatureLayer<Point2, Point2, ArrowPointSymbol, CartesianSpace2d>>>;
pub type PliLayer = Arc<RwLock<FeatureLayer<Point2, PliFeature, PliArrowSymbol, CartesianSpace2d>>>;

#[derive(Clone, Default)]
pub struct CurrentLayers {
    pub self_marker_layer: Option<SelfMarkerLayer>,
    pub draw_layer: Option<DrawLayer>,
    pub marker_layer: Option<MarkerLayer>,
    pub pli_layer: Option<PliLayer>,
}
pub type CurrentLayersState = Arc<RwLock<CurrentLayers>>;

#[derive(Clone)]
pub struct LayerManager {
    state: CurrentLayersState,
}

impl LayerManager {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(Default::default())),
        }
    }

    pub fn state(&self) -> CurrentLayersState {
        self.state.clone()
    }

    pub fn set_draw_layer(&self, map: &mut Map) -> DrawLayer {
        if let Some(existing) = self.state.read().draw_layer.clone() {
            return existing;
        }

        let opts = FeatureLayerOptions {
            sort_by_depth: false,
            buffer_size_limit: 25_000_000,
            use_antialiasing: true,
        };
        let draw_layer = FeatureLayer::new(
            Vec::<ShapeFeature>::new(),
            ShapeSymbol::default(),
            Crs::EPSG3857,
        )
        .with_options(opts);

        let layer = Arc::new(RwLock::new(draw_layer));
        map.add_layer(layer.clone());
        self.state.write().draw_layer = Some(layer.clone());
        layer
    }

    pub fn set_marker_layer(&self, map: &mut Map) -> MarkerLayer {
        if let Some(existing) = self.state.read().marker_layer.clone() {
            return existing;
        }

        let opts = FeatureLayerOptions {
            sort_by_depth: false,
            buffer_size_limit: 5_000_000,
            use_antialiasing: true,
        };
        let marker_layer = FeatureLayer::new(
            Vec::<ShapeFeature>::new(),
            ShapeSymbol::default(),
            Crs::EPSG3857,
        )
        .with_options(opts);

        let layer = Arc::new(RwLock::new(marker_layer));
        map.add_layer(layer.clone());
        self.state.write().marker_layer = Some(layer.clone());
        layer
    }

    pub fn set_self_marker_layer(
        &self,
        map: &mut Map,
        symbol: ArrowPointSymbol,
    ) -> SelfMarkerLayer {
        let layer: SelfMarkerLayer = Arc::new(RwLock::new(FeatureLayer::new(
            Vec::new(),
            symbol,
            Crs::EPSG3857,
        )));

        map.add_layer(layer.clone());
        self.state.write().self_marker_layer = Some(layer.clone());
        layer
    }

    pub fn set_pli_layer(&self, map: &mut Map, symbol: PliArrowSymbol) -> PliLayer {
        if let Some(existing) = self.state.read().pli_layer.clone() {
            return existing;
        }

        let layer: PliLayer = Arc::new(RwLock::new(FeatureLayer::new(
            Vec::new(),
            symbol,
            Crs::EPSG3857,
        )));

        map.add_layer(layer.clone());
        self.state.write().pli_layer = Some(layer.clone());
        layer
    }
}
