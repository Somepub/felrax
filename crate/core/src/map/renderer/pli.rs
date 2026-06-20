use crate::map::{
    pli::{PliLocationUpdate, PliRecord},
    renderer::{
        layers::{LayerRegistry, PliLayer},
        symbols::pli_point::PliArrowSymbol,
    },
    shape::screen_points_to_symbol_diameter_px,
};
use egui::ahash::{HashMap, HashMapExt as _};
use galileo::{
    Map as GalileoMap,
    layer::{FeatureId, feature_layer::Feature},
};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geo::{Crs, NewGeoPoint as _, impls::GeoPoint2d},
    geometry::Geom,
};
use log::debug;

#[derive(Debug, Clone)]
pub struct PliRenderFeature {
    pub uid: String,
    pub callsign: String,
    pub geom: Geom<Point2>,
    pub stale: bool,
    pub ts: u64,
    pub has_unread: bool,
}

impl Feature for PliRenderFeature {
    type Geom = Geom<Point2>;

    fn geometry(&self) -> &Self::Geom {
        &self.geom
    }
}

pub struct PliRenderer {
    layer: Option<PliLayer>,
    features: HashMap<String, FeatureId>,
}

impl PliRenderer {
    pub fn new() -> Self {
        Self {
            layer: None,
            features: HashMap::new(),
        }
    }

    pub fn init_layer(&mut self, map: &mut GalileoMap, layers: &LayerRegistry) -> bool {
        if self.layer.is_some() {
            return false;
        }

        let symbol_diameter_points = 7.0;
        let size_px = screen_points_to_symbol_diameter_px(map, symbol_diameter_points);
        let symbol = PliArrowSymbol::new(size_px);

        let layer = layers.ensure_pli_layer(map, symbol);

        self.layer = Some(layer);

        true
    }

    pub fn upsert_location(&mut self, update: &PliLocationUpdate, record: &PliRecord) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let geom = project_location(update.lat, update.lon);

        let mut layer = layer.write();

        match self.features.get(&update.uid).copied() {
            Some(id) => {
                if let Some(feature) = layer.features_mut().get_mut(id) {
                    feature.geom = geom;
                    feature.callsign = record.callsign.clone();
                    feature.stale = record.stale;
                    feature.ts = record.ts;
                    feature.has_unread = record.unread;
                }

                layer.update_feature(id);

                debug!("Updated PLI feature {:?}", id);
            }

            None => {
                let id = layer.features_mut().add(PliRenderFeature {
                    uid: record.uid.clone(),
                    callsign: record.callsign.clone(),
                    geom,
                    stale: record.stale,
                    ts: record.ts,
                    has_unread: record.unread,
                });

                layer.update_feature(id);
                self.features.insert(update.uid.clone(), id);

                debug!("Added PLI feature {:?}", id);
            }
        }

        true
    }

    pub fn set_unread(&mut self, uid: &str, unread: bool) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let Some(id) = self.features.get(uid).copied() else {
            return false;
        };

        let mut layer = layer.write();

        let Some(feature) = layer.features_mut().get_mut(id) else {
            return false;
        };

        if feature.has_unread == unread {
            return false;
        }

        feature.has_unread = unread;
        layer.update_feature(id);

        true
    }

    pub fn set_stale(&mut self, uid: &str, stale: bool) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let Some(id) = self.features.get(uid).copied() else {
            return false;
        };

        let mut layer = layer.write();

        let Some(feature) = layer.features_mut().get_mut(id) else {
            return false;
        };

        if feature.stale == stale {
            return false;
        }

        feature.stale = stale;
        layer.update_feature(id);

        true
    }

    pub fn remove(&mut self, uid: &str) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let Some(id) = self.features.remove(uid) else {
            return false;
        };

        let mut layer = layer.write();

        layer.features_mut().remove(id);
        layer.update_feature(id);

        true
    }

    pub fn hit_test(&self, map: &mut GalileoMap, screen_pos: Point2<f64>) -> Option<String> {
        let Some(layer) = &self.layer else {
            return None;
        };

        let layer = layer.read();

        for (uid, feature_id) in &self.features {
            let Some(feature) = layer.features().get(*feature_id) else {
                continue;
            };

            let Geom::Point(point) = feature.geom else {
                continue;
            };

            let Some(screen_anchor) = map.view().map_to_screen(point) else {
                continue;
            };

            #[cfg(target_os = "android")]
            let hit_radius = 24.0_f64;

            #[cfg(not(target_os = "android"))]
            let hit_radius = 10.0_f64;

            let dx = screen_pos.x() - screen_anchor.x();
            let dy = screen_pos.y() - screen_anchor.y();

            if (dx * dx + dy * dy).sqrt() <= hit_radius {
                return Some(uid.clone());
            }
        }

        None
    }

    pub fn invalidate_all(&self) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let layer = layer.read();

        for id in self.features.values() {
            layer.update_feature(*id);
        }

        true
    }
}

fn project_location(lat: f64, lon: f64) -> Geom<Point2> {
    let projected = Crs::EPSG3857
        .get_projection::<GeoPoint2d, Point2>()
        .and_then(|projection| projection.project(&GeoPoint2d::latlon(lat, lon)))
        .expect("projection failed");

    Geom::Point(Point2::new(projected.x(), projected.y()))
}
