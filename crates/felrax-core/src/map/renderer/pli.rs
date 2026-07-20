use crate::map::{
    MapSymbolSize,
    pli::{PliLocationUpdate, PliRecord},
    renderer::{
        layers::{LayerRegistry, PliLayer},
        symbols::pli_point::PliArrowSymbol,
    },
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

        let size_px = MapSymbolSize::PliMarker.physical_pixels(map);
        let label_size_px = MapSymbolSize::PliLabel.physical_pixels(map);
        let label_outline_px = MapSymbolSize::PliLabelOutline.physical_pixels(map);
        let symbol = PliArrowSymbol::new(size_px, label_size_px, label_outline_px);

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

    pub fn hit_test_all(&self, map: &mut GalileoMap, screen_pos: Point2<f64>) -> Vec<String> {
        let Some(layer) = &self.layer else {
            log::info!("PLI hit-test skipped because the PLI layer is not initialized");
            return Vec::new();
        };

        let layer = layer.read();
        let hit_radius = MapSymbolSize::PliMarker.points() as f64 * 1.5;
        let mut closest: Option<(&str, Point2, f64)> = None;
        let mut hits = Vec::new();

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

            let dx = screen_pos.x() - screen_anchor.x();
            let dy = screen_pos.y() - screen_anchor.y();
            let distance = (dx * dx + dy * dy).sqrt();

            if distance <= hit_radius {
                log::info!(
                    "PLI hit-test matched uid={uid}, click={screen_pos:?}, anchor={screen_anchor:?}, distance={distance}, radius={hit_radius}"
                );
                hits.push((uid.clone(), distance));
            }

            if closest
                .as_ref()
                .is_none_or(|(_, _, closest_distance)| distance < *closest_distance)
            {
                closest = Some((uid, screen_anchor, distance));
            }
        }

        if hits.is_empty()
            && let Some((uid, anchor, distance)) = closest
        {
            log::info!(
                "PLI hit-test missed; nearest uid={uid}, click={screen_pos:?}, anchor={anchor:?}, distance={distance}, radius={hit_radius}"
            );
        } else if hits.is_empty() {
            log::info!("PLI hit-test found no rendered PLI features");
        }

        hits.sort_by(|left, right| left.1.total_cmp(&right.1));
        hits.into_iter().map(|(uid, _)| uid).collect()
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
