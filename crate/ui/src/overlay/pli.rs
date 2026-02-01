use eframe::egui::ahash::{HashMap, HashMapExt as _};
use galileo::Map;
use galileo::layer::FeatureId;
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use galileo_types::geo::impls::GeoPoint2d;
use galileo_types::geo::{Crs, NewGeoPoint as _};

use galileo_types::geometry::Geom;
use log::{debug, warn};
use parking_lot::RwLock;
use serde_json::de;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::overlay::layer::{LayerManager, PliFeature, PliLayer};
use crate::overlay::screen_px_to_symbol_diameter;
use crate::symbols::pli_point::PliArrowSymbol;
use felrax_core::felrax_message::Pli as PliEntry;

pub struct Pli {
    layer: Option<PliLayer>,
    features: HashMap<String, FeatureId>,
    outline_enabled: Arc<AtomicBool>,
    entries: HashMap<String, PliEntry>,
}

pub type PliHandle = Arc<RwLock<Pli>>;

impl Pli {
    pub fn new() -> Self {
        Self {
            layer: None,
            features: HashMap::new(),
            outline_enabled: Arc::new(AtomicBool::new(true)),
            entries: HashMap::new(),
        }
    }

    pub fn init_layer(&mut self, map: &mut Map, manager: &LayerManager, dpi_factor: f32) {
        if self.layer.is_some() {
            return;
        }

        let size = screen_px_to_symbol_diameter(map, 7.0);

        let symbol = PliArrowSymbol::new(size, self.outline_enabled.clone(), dpi_factor);
        let layer = manager.set_pli_layer(map, symbol);

        self.layer = Some(layer);
    }

    pub fn update_pli(&mut self, uid: String, callsign: String, lat: f64, lon: f64) {
        let Some(layer) = &self.layer else { return };

        let projected = Crs::EPSG3857
            .get_projection::<GeoPoint2d, Point2>()
            .and_then(|p| p.project(&GeoPoint2d::latlon(lat, lon)))
            .expect("projection failed");

        let geom = Geom::Point(Point2::new(projected.x(), projected.y()));
        let mut layer = layer.write();

        match self.features.get(&uid).copied() {
            Some(id) => {
                if let Some(feature) = layer.features_mut().get_mut(id) {
                    feature.geom = geom;
                    feature.callsign = callsign;
                }
                layer.update_feature(id);
                debug!("Updated PLI feature {:?}", id);
            }
            None => {
                let id = layer.features_mut().add(PliFeature {
                    uid: uid.clone(),
                    callsign,
                    geom,
                });
                layer.update_feature(id);
                self.features.insert(uid, id);
                debug!("Added PLI feature {:?}", id);
            }
        }
    }

    pub fn remove_pli(&mut self, uid: &str) {
        let Some(layer) = &self.layer else { return };
        let Some(id) = self.features.remove(uid) else {
            return;
        };

        layer.write().features_mut().remove(id);
    }

    pub fn update_from_proto(
        &mut self,
        uid: String,
        callsign: String,
        lat: f64,
        lon: f64,
        map: &mut Map,
        manager: &LayerManager,
    ) {
        self.entries.insert(
            uid.clone(),
            PliEntry {
                uid: uid.clone(),
                callsign: callsign.clone(),
            },
        );

        self.update_pli(uid, callsign, lat, lon);
    }
}
