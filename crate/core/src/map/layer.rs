use galileo::Map;
use galileo::layer::FeatureLayer;
use galileo::layer::feature_layer::Feature;
use galileo::symbol::Symbol;
use galileo_types::cartesian::Point2;
use galileo_types::geo::Crs;
use galileo_types::geometry::Geom;
use galileo_types::geometry_type::CartesianSpace2d;
use parking_lot::RwLock;
use std::sync::Arc;

use crate::symbols::arrow_point::ArrowPointSymbol;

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

pub type SelfMarkerLayer =
    Arc<RwLock<FeatureLayer<Point2, Point2, ArrowPointSymbol, CartesianSpace2d>>>;

pub type PliLayer<S> = Arc<RwLock<FeatureLayer<Point2, PliFeature, S, CartesianSpace2d>>>;

#[derive(Clone, Default)]
pub struct CurrentLayers<S: Default + Send + Sync> {
    pub self_marker_layer: Option<SelfMarkerLayer>,
    pub pli_layer: Option<PliLayer<S>>,
}

#[derive(Clone)]
pub struct LayerManager<S: Default + Send + Sync> {
    state: Arc<RwLock<CurrentLayers<S>>>,
}

impl<S: Default + Send + Sync + 'static> LayerManager<S> {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(Default::default())),
        }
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
}

impl<S: Default + Symbol<PliFeature> + Send + Sync + 'static> LayerManager<S> {
    pub fn set_pli_layer(&self, map: &mut Map, symbol: S) -> PliLayer<S> {
        if let Some(existing) = self.state.read().pli_layer.clone() {
            return existing;
        }

        let layer: PliLayer<S> = Arc::new(RwLock::new(FeatureLayer::new(
            Vec::new(),
            symbol,
            Crs::EPSG3857,
        )));

        map.add_layer(layer.clone());
        self.state.write().pli_layer = Some(layer.clone());
        layer
    }
}
