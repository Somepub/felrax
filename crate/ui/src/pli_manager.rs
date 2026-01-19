use felrax_core::pli::Pli;
use galileo::layer::{FeatureId, FeatureLayer};
use galileo::symbol::CirclePointSymbol;
use galileo::{Color, Map};
use galileo_types::cartesian::Point2;
use galileo_types::geo::Crs;
use galileo_types::geometry_type::CartesianSpace2d;
use log::{info, warn};
use parking_lot::RwLock;
use std::sync::Arc;

pub type PliLayer = Arc<RwLock<FeatureLayer<Point2, Point2, CirclePointSymbol, CartesianSpace2d>>>;

pub struct PliManager {
    pli_layer: Option<PliLayer>,
    my_feature_id: Option<FeatureId>,
}

impl PliManager {
    pub fn new() -> Self {
        Self {
            pli_layer: None,
            my_feature_id: None,
        }
    }

    pub fn init_layer(&mut self, map: &mut Map) {
        if self.pli_layer.is_some() {
            return;
        }

        let symbol = CirclePointSymbol::new(Color::WHITE, 0.5);

        let layer: PliLayer = Arc::new(RwLock::new(FeatureLayer::new(
            Vec::new(),
            symbol,
            Crs::EPSG3857,
        )));

        map.add_layer(layer.clone());
        self.pli_layer = Some(layer);
    }

    pub fn update_my_position(&mut self, lat: f64, lon: f64, heading: f64) {
        let Some(layer) = &self.pli_layer else {
            return;
        };

        let (x, y) = latlon_to_web_mercator(lat, lon);
        let mut layer = layer.write();

        match self.my_feature_id {
            Some(id) => {
                let feature_id = FeatureId::from(id);
                if let Some(p) = layer.features_mut().get_mut(feature_id) {
                    *p = Point2::new(x, y);
                    layer.update_feature(feature_id);
                    info!("Updated my PLI position");
                }
            }
            None => {
                let id = layer.features_mut().add(Point2::new(x, y));
                layer.update_feature(id);
                self.my_feature_id = Some(FeatureId::from(id));
            }
        }
    }
}

fn latlon_to_web_mercator(lat: f64, lon: f64) -> (f64, f64) {
    let x = lon.to_radians() * 6378137.0;
    let y = (lat.to_radians().tan().asinh()) * 6378137.0;
    (x, y)
}
