use galileo::Color;
use galileo::Map;
use galileo::layer::{FeatureId, FeatureLayer};

use galileo_types::cartesian::Point2;
use galileo_types::geo::Crs;
use galileo_types::geometry_type::CartesianSpace2d;

use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

use crate::arrow_point::{ArrowPointSymbol, heading_rad_to_idx};

pub type PliLayer = Arc<RwLock<FeatureLayer<Point2, Point2, ArrowPointSymbol, CartesianSpace2d>>>;

pub struct PliManager {
    pli_layer: Option<PliLayer>,
    my_feature_id: Option<FeatureId>,
    heading_idx: Arc<AtomicU16>,
}

impl PliManager {
    pub fn new() -> Self {
        Self {
            pli_layer: None,
            my_feature_id: None,
            heading_idx: Arc::new(AtomicU16::new(0)),
        }
    }

    pub fn init_layer(&mut self, map: &mut Map) {
        if self.pli_layer.is_some() {
            return;
        }

        let symbol =
            ArrowPointSymbol::new(0.3, self.heading_idx.clone()).with_outline(Color::BLACK, 0.1);

        let layer: PliLayer = Arc::new(RwLock::new(FeatureLayer::new(
            Vec::new(),
            symbol,
            Crs::EPSG3857,
        )));

        map.add_layer(layer.clone());
        self.pli_layer = Some(layer);
    }

    pub fn update_my_position(&mut self, lat: f64, lon: f64, heading_rad: f64) {
        let Some(layer) = &self.pli_layer else {
            return;
        };

        self.heading_idx
            .store(heading_rad_to_idx(heading_rad), Ordering::Relaxed);

        let (x, y) = latlon_to_web_mercator(lat, lon);
        let mut layer = layer.write();

        match self.my_feature_id {
            Some(id) => {
                let fid = FeatureId::from(id);
                if let Some(p) = layer.features_mut().get_mut(fid) {
                    *p = Point2::new(x, y);
                }
                layer.update_feature(fid);
            }
            None => {
                let id = layer.features_mut().add(Point2::new(x, y));
                layer.update_feature(id);
                self.my_feature_id = Some(FeatureId::from(id));
            }
        }
    }

    pub fn invalidate(&mut self) {
        let Some(layer) = &self.pli_layer else { return };
        let Some(id) = self.my_feature_id else { return };

        layer.write().update_feature(FeatureId::from(id));
    }
}

fn latlon_to_web_mercator(lat: f64, lon: f64) -> (f64, f64) {
    let r = 6_378_137.0;
    let x = lon.to_radians() * r;
    let y = (lat.to_radians().tan().asinh()) * r;
    (x, y)
}
