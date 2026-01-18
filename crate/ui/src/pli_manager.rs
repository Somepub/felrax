use core::pli::Pli;
use galileo::layer::FeatureLayer;
use galileo::symbol::CirclePointSymbol;
use galileo::{Color, Map};
use galileo_types::cartesian::Point2;
use galileo_types::geo::Crs;
use galileo_types::geometry_type::CartesianSpace2d;
use parking_lot::RwLock;
use std::sync::Arc;

pub type PliLayer = Arc<RwLock<FeatureLayer<Point2, Point2, CirclePointSymbol, CartesianSpace2d>>>;
pub type PliState = Arc<RwLock<Option<Pli>>>;

pub struct PliManager {
    pli_layer: Option<PliLayer>,
    my_position: PliState,
}

impl PliManager {
    pub fn new() -> Self {
        Self {
            pli_layer: None,
            my_position: Arc::new(RwLock::new(None)),
        }
    }

    pub fn update_my_position(&mut self, map: &mut Map, lat: f64, lon: f64) {
        let pli = Pli::my_position(lat, lon);
        *self.my_position.write() = Some(pli.clone());

        if self.pli_layer.is_none() {
            let point_symbol = CirclePointSymbol::new(Color::WHITE, 8.0);
            let layer: PliLayer = Arc::new(RwLock::new(FeatureLayer::new(
                vec![],
                point_symbol,
                Crs::EPSG3857,
            )));
            map.add_layer(layer.clone());
            self.pli_layer = Some(layer);
        }

        if let Some(ref layer) = self.pli_layer {
            let mut l = layer.write();
            let feature_ids: Vec<_> = l.features_mut().iter_mut().map(|(id, _)| id).collect();
            for id in feature_ids {
                l.features_mut().remove(id);
            }
            let point = Point2::new(lon, lat);
            let id = l.features_mut().add(point);
            l.update_feature(id);
        }

        map.redraw();
    }

    pub fn get_my_position(&self) -> Option<Pli> {
        self.my_position.read().clone()
    }
}
