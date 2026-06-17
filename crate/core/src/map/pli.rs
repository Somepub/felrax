use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use galileo::Map;
use galileo::layer::FeatureId;
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use galileo_types::geo::impls::GeoPoint2d;
use galileo_types::geo::{Crs, NewGeoPoint as _};
use galileo_types::geometry::Geom;
use parking_lot::RwLock;

use crate::map::layer::{LayerManager, PliFeature, PliLayer};
use crate::map::pli_symbol::SimplePliSymbol;

const STALE_SECS: u64 = 15 * 60;
const REMOVE_SECS: u64 = 30 * 60;
const TICK_INTERVAL_SECS: u64 = 10;

pub struct Pli {
    pub layer: Option<PliLayer<SimplePliSymbol>>,
    pub features: HashMap<String, FeatureId>,
    last_seen: HashMap<String, Instant>,
    last_tick: Instant,
}

pub type PliHandle = Arc<RwLock<Pli>>;

impl Pli {
    pub fn new() -> Self {
        let past = Instant::now()
            .checked_sub(Duration::from_secs(TICK_INTERVAL_SECS + 1))
            .unwrap_or_else(Instant::now);

        Self {
            layer: None,
            features: HashMap::new(),
            last_seen: HashMap::new(),
            last_tick: past,
        }
    }

    pub fn init_layer(
        &mut self,
        map: &mut Map,
        manager: &LayerManager<SimplePliSymbol>,
        size_px: f32,
    ) {
        if self.layer.is_some() {
            return;
        }
        let symbol = SimplePliSymbol::new(size_px);
        let layer = manager.set_pli_layer(map, symbol);
        self.layer = Some(layer);
    }

    pub fn update_pli(&mut self, uid: String, callsign: String, lat: f64, lon: f64, ts: u64) {
        let Some(layer) = &self.layer else { return };

        let projected = Crs::EPSG3857
            .get_projection::<GeoPoint2d, Point2>()
            .and_then(|p| p.project(&GeoPoint2d::latlon(lat, lon)))
            .expect("projection failed");

        let geom = Geom::Point(Point2::new(projected.x(), projected.y()));

        self.last_seen.insert(uid.clone(), Instant::now());

        let mut layer = layer.write();

        match self.features.get(&uid).copied() {
            Some(id) => {
                if let Some(feature) = layer.features_mut().get_mut(id) {
                    feature.geom = geom;
                    feature.callsign = callsign;
                    feature.stale = false;
                    feature.ts = ts;
                }
                layer.update_feature(id);
            }
            None => {
                let id = layer.features_mut().add(PliFeature {
                    uid: uid.clone(),
                    callsign,
                    geom,
                    stale: false,
                    ts,
                    has_unread: false,
                });
                layer.update_feature(id);
                self.features.insert(uid, id);
            }
        }
    }

    pub fn remove_pli(&mut self, uid: &str) {
        let Some(layer) = &self.layer else { return };
        let Some(id) = self.features.remove(uid) else {
            return;
        };

        let mut layer = layer.write();
        layer.features_mut().remove(id);
        layer.update_feature(id);
    }

    pub fn tick(&mut self) -> bool {
        if self.last_tick.elapsed().as_secs() < TICK_INTERVAL_SECS {
            return false;
        }
        self.last_tick = Instant::now();

        let now = Instant::now();
        let stale_threshold = Duration::from_secs(STALE_SECS);
        let remove_threshold = Duration::from_secs(REMOVE_SECS);

        let to_remove: Vec<String> = self
            .last_seen
            .iter()
            .filter(|(_, t)| now.duration_since(**t) >= remove_threshold)
            .map(|(uid, _)| uid.clone())
            .collect();

        let mut changed = !to_remove.is_empty();

        for uid in &to_remove {
            self.remove_pli(uid);
            self.last_seen.remove(uid);
        }

        let Some(layer) = self.layer.clone() else {
            return changed;
        };
        let mut layer_write = layer.write();

        for (uid, last) in &self.last_seen {
            let Some(&id) = self.features.get(uid) else {
                continue;
            };
            if let Some(feature) = layer_write.features_mut().get_mut(id) {
                let new_stale = now.duration_since(*last) >= stale_threshold;
                if feature.stale != new_stale {
                    feature.stale = new_stale;
                    changed = true;
                }
            }
            layer_write.update_feature(id);
        }

        changed
    }

    pub fn set_unread(&mut self, uid: &str, unread: bool) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };
        let Some(&id) = self.features.get(uid) else {
            return false;
        };
        let mut layer = layer.write();
        if let Some(feature) = layer.features_mut().get_mut(id) {
            if feature.has_unread != unread {
                feature.has_unread = unread;
                layer.update_feature(id);
                return true;
            }
        }
        false
    }
}
