use felrax_core::pli::Pli;
use galileo::layer::FeatureLayer;
use galileo::symbol::CirclePointSymbol;
use galileo::{Color, Map};
use galileo_types::cartesian::Point2;
use galileo_types::geo::Crs;
use galileo_types::geometry_type::CartesianSpace2d;
use log::debug;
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
        debug!("Updating my position to ({}, {})", lat, lon);
        let pli = Pli::my_position(lat, lon);
        *self.my_position.write() = Some(pli);

        if self.pli_layer.is_none() {
            debug!("Creating new PLI layer");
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
            debug!("has layer");
            let mut l = layer.write();
            let feature_ids: Vec<_> = l.features_mut().iter_mut().map(|(id, _)| id).collect();

            for id in feature_ids {
                l.features_mut().remove(id);
            }

            let (x, y) = self.latlon_to_web_mercator(lat, lon);
            let id = l.features_mut().add(Point2::new(x, y));
            l.update_feature(id);
            debug!("Updated my position");
        }
    }

    pub fn get_my_position(&self) -> Option<Pli> {
        self.my_position.read().clone()
    }

    fn latlon_to_web_mercator(&self, lat: f64, lon: f64) -> (f64, f64) {
        let x = lon.to_radians() * 6378137.0;
        let y = (lat.to_radians().tan().ln()) * 6378137.0;
        (x, y)
    }
}
