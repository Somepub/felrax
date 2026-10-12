use crate::map::{
    MapSymbolSize,
    pli::{PliLocationUpdate, PliRecord, display_callsign},
    renderer::{
        distance_to_screen_polygon,
        layers::{LayerRegistry, PliLayer},
        symbols::pli_point::PliArrowSymbol,
    },
};
use crate::profile::PliSymbolSettings;
use egui::ahash::{HashMap, HashMapExt as _};
use galileo::{
    Map as GalileoMap,
    layer::{FeatureId, feature_layer::Feature},
};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geometry::Geom,
};
use parking_lot::RwLock;
use std::sync::Arc;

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
    playback_positions: HashMap<String, Geom<Point2>>,
    symbol_settings: Arc<RwLock<PliSymbolSettings>>,
}

const MIN_VISIBLE_MOVEMENT_PX: f64 = 0.5;

impl PliRenderer {
    pub fn new(symbol_settings: Arc<RwLock<PliSymbolSettings>>) -> Self {
        Self {
            layer: None,
            features: HashMap::new(),
            playback_positions: HashMap::new(),
            symbol_settings,
        }
    }

    pub fn init_layer(&mut self, map: &mut GalileoMap, layers: &LayerRegistry) -> bool {
        if self.layer.is_some() {
            return false;
        }

        let size_px = MapSymbolSize::PliMarker.physical_pixels(map);
        let chat_size_px = MapSymbolSize::PliChatBadge.physical_pixels(map);
        let label_size_px = MapSymbolSize::PliLabel.physical_pixels(map);
        let label_outline_px = MapSymbolSize::PliLabelOutline.physical_pixels(map);
        let symbol = PliArrowSymbol::new(
            size_px,
            chat_size_px,
            label_size_px,
            label_outline_px,
            self.symbol_settings.clone(),
        );

        let layer = layers.ensure_pli_layer(map, symbol);

        self.layer = Some(layer);

        true
    }

    pub fn set_symbol_settings(&mut self, settings: PliSymbolSettings) -> bool {
        {
            let mut current = self.symbol_settings.write();
            if *current == settings {
                return false;
            }
            *current = settings;
        }
        let Some(layer) = &self.layer else {
            return false;
        };
        let layer = layer.write();
        for id in self.features.values().copied() {
            layer.update_feature(id);
        }
        !self.features.is_empty()
    }

    pub fn upsert_location(
        &mut self,
        map: &GalileoMap,
        update: &PliLocationUpdate,
        record: &PliRecord,
    ) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let geom = self
            .playback_positions
            .get(&update.uid)
            .cloned()
            .unwrap_or_else(|| project_location(update.lat, update.lon));
        let callsign = display_callsign(&record.callsign, &record.uid);

        let mut layer = layer.write();

        match self.features.get(&update.uid).copied() {
            Some(id) => {
                if let Some(feature) = layer.features_mut().get_mut(id) {
                    let position_changed =
                        feature.geom != geom && visible_movement(map, &feature.geom, &geom);
                    let visual_changed = position_changed
                        || feature.callsign != callsign
                        || feature.stale != record.stale
                        || feature.has_unread != record.unread;
                    if position_changed {
                        feature.geom = geom;
                    }
                    feature.callsign.clone_from(&callsign);
                    feature.stale = record.stale;
                    feature.ts = record.ts;
                    feature.has_unread = record.unread;

                    if !visual_changed {
                        return false;
                    }
                }

                layer.update_feature(id);

                log::trace!("Updated PLI feature {:?}", id);
            }

            None => {
                let id = layer.features_mut().add(PliRenderFeature {
                    uid: record.uid.clone(),
                    callsign,
                    geom,
                    stale: record.stale,
                    ts: record.ts,
                    has_unread: record.unread,
                });

                layer.update_feature(id);
                self.features.insert(update.uid.clone(), id);

                log::trace!("Added PLI feature {:?}", id);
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

    pub fn set_callsign(&mut self, uid: &str, callsign: &str) -> bool {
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
        if feature.callsign == callsign {
            return false;
        }
        feature.callsign = callsign.to_owned();
        layer.update_feature(id);
        true
    }

    pub fn set_position(&mut self, uid: &str, lat: f64, lon: f64) -> bool {
        let geom = project_location(lat, lon);
        self.playback_positions.insert(uid.to_owned(), geom.clone());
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
        if feature.geom == geom {
            return false;
        }
        feature.geom = geom;
        layer.update_feature(id);
        true
    }

    pub fn clear_position_override(&mut self, uid: &str, lat: f64, lon: f64) -> bool {
        self.playback_positions.remove(uid);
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
        let geom = project_location(lat, lon);
        if feature.geom == geom {
            return false;
        }
        feature.geom = geom;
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
        self.playback_positions.remove(uid);

        let mut layer = layer.write();

        layer.features_mut().remove(id);
        layer.update_feature(id);

        true
    }

    pub fn hit_test_all(&self, map: &mut GalileoMap, screen_pos: Point2<f64>) -> Vec<String> {
        let Some(layer) = &self.layer else {
            log::trace!("PLI hit-test skipped because the PLI layer is not initialized");
            return Vec::new();
        };

        let layer = layer.read();
        let marker_size = MapSymbolSize::PliMarker.points() as f64;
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
            let marker_polygon = [
                Point2::new(screen_anchor.x() + marker_size, screen_anchor.y()),
                Point2::new(
                    screen_anchor.x() + marker_size * 0.5,
                    screen_anchor.y() + marker_size * 0.866_025_4,
                ),
                Point2::new(
                    screen_anchor.x() - marker_size * 0.5,
                    screen_anchor.y() + marker_size * 0.866_025_4,
                ),
                Point2::new(screen_anchor.x() - marker_size, screen_anchor.y()),
                Point2::new(
                    screen_anchor.x() - marker_size * 0.5,
                    screen_anchor.y() - marker_size * 0.866_025_4,
                ),
                Point2::new(
                    screen_anchor.x() + marker_size * 0.5,
                    screen_anchor.y() - marker_size * 0.866_025_4,
                ),
            ];
            let marker_distance = distance_to_screen_polygon(screen_pos, &marker_polygon);

            let label_size = MapSymbolSize::PliLabel.points() as f64;
            let label_width = feature.callsign.chars().count() as f64 * label_size * 0.68 + 10.0;
            let label_height = label_size * 1.5;
            let label_offset = marker_size * 2.0 + (marker_size * 0.15).clamp(2.0, 10.0);
            let label_distance = distance_to_rect(
                screen_pos,
                screen_anchor.x() - label_width * 0.5 - 1.0,
                screen_anchor.y() - label_offset - 1.0,
                screen_anchor.x() + label_width * 0.5 + 1.0,
                screen_anchor.y() - label_offset + label_height + 1.0,
            );

            if marker_distance <= 3.0 || label_distance <= 0.0 {
                log::trace!(
                    "PLI hit-test matched uid={uid}, click={screen_pos:?}, anchor={screen_anchor:?}, marker_distance={marker_distance}, label_distance={label_distance}"
                );
                hits.push((uid.clone(), marker_distance.min(label_distance)));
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
            log::trace!(
                "PLI hit-test missed; nearest uid={uid}, click={screen_pos:?}, anchor={anchor:?}, distance={distance}"
            );
        } else if hits.is_empty() {
            log::trace!("PLI hit-test found no rendered PLI features");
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

fn distance_to_rect(point: Point2, left: f64, top: f64, right: f64, bottom: f64) -> f64 {
    let dx = if point.x() < left {
        left - point.x()
    } else if point.x() > right {
        point.x() - right
    } else {
        0.0
    };
    let dy = if point.y() < top {
        top - point.y()
    } else if point.y() > bottom {
        point.y() - bottom
    } else {
        0.0
    };
    (dx * dx + dy * dy).sqrt()
}

fn project_location(lat: f64, lon: f64) -> Geom<Point2> {
    Geom::Point(crate::map::lat_lon_to_web_mercator(lat, lon))
}

fn visible_movement(map: &GalileoMap, old: &Geom<Point2>, new: &Geom<Point2>) -> bool {
    let (Geom::Point(old), Geom::Point(new)) = (old, new) else {
        return true;
    };
    let Some(old) = map.view().map_to_screen(*old) else {
        return true;
    };
    let Some(new) = map.view().map_to_screen(*new) else {
        return true;
    };
    let dx = old.x() - new.x();
    let dy = old.y() - new.y();
    (dx * dx + dy * dy).sqrt() >= MIN_VISIBLE_MOVEMENT_PX
}
