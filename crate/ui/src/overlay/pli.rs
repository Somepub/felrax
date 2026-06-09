use eframe::egui::ahash::{HashMap, HashMapExt as _};
use galileo::Map;
use galileo::control::{EventPropagation, MouseButton, UserEvent, UserEventHandler};
use galileo::layer::FeatureId;
use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use galileo_types::geo::impls::GeoPoint2d;
use galileo_types::geo::{Crs, NewGeoPoint as _};

use galileo_types::geometry::Geom;
use log::debug;
use parking_lot::RwLock;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::overlay::chat::ChatHandle;
use crate::overlay::layer::{LayerManager, PliFeature, PliLayer};
use crate::overlay::{OverlayHandle, screen_points_to_symbol_diameter_px};
use crate::symbols::pli_point::PliArrowSymbol;
use felrax_core::felrax_message::Pli as PliEntry;

const STALE_SECS: u64 = 15 * 60;
const REMOVE_SECS: u64 = 30 * 60;
const TICK_INTERVAL_SECS: u64 = 10;

pub struct Pli {
    pub layer: Option<PliLayer>,
    pub features: HashMap<String, FeatureId>,
    pub entries: HashMap<String, PliEntry>,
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
            entries: HashMap::new(),
            last_seen: HashMap::new(),
            last_tick: past,
        }
    }

    pub fn init_layer(&mut self, map: &mut Map, manager: &LayerManager) {
        if self.layer.is_some() {
            return;
        }

        let symbol_diameter_points = 7.0;

        let size_px = screen_points_to_symbol_diameter_px(map, symbol_diameter_points);

        let symbol = PliArrowSymbol::new(size_px);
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
                debug!("Updated PLI feature {:?}", id);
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
                debug!("Added PLI feature {:?}", id);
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

    pub fn update_from_proto(
        &mut self,
        uid: String,
        callsign: String,
        lat: f64,
        lon: f64,
        ts: u64,
    ) {
        self.entries.insert(
            uid.clone(),
            PliEntry {
                uid: uid.clone(),
                callsign: callsign.clone(),
                ts,
            },
        );

        self.update_pli(uid, callsign, lat, lon, ts);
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
            debug!("PLI {} expired (>30 min), removing from map", uid);
            self.remove_pli(uid);
            self.last_seen.remove(uid);
            self.entries.remove(uid);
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
                    debug!(
                        "PLI {} stale={} (age={}s)",
                        uid,
                        new_stale,
                        now.duration_since(*last).as_secs()
                    );
                    feature.stale = new_stale;
                    changed = true;
                }
            }
            layer_write.update_feature(id);
        }

        changed
    }

    pub fn handle_bubble_click(
        &self,
        map: &mut Map,
        screen_pos: Point2<f64>,
        chat: &ChatHandle,
    ) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let layer_read = layer.read();

        for (uid, feature_id) in &self.features {
            let Some(feature) = layer_read.features().get(*feature_id) else {
                continue;
            };

            let Geom::Point(p) = feature.geom else {
                continue;
            };

            let Some(screen_anchor) = map.view().map_to_screen(p) else {
                continue;
            };

            #[cfg(target_os = "android")]
            let hit_radius = 24.0_f64;
            #[cfg(not(target_os = "android"))]
            let hit_radius = 10.0_f64;

            let dx = screen_pos.x() - screen_anchor.x();
            let dy = screen_pos.y() - screen_anchor.y();
            let hit_symbol = (dx * dx + dy * dy).sqrt() <= hit_radius;

            if hit_symbol {
                {
                    let mut chat_write = chat.write();

                    if chat_write.active_uid.as_ref() == Some(uid) {
                        chat_write.active_uid = None;
                    } else {
                        chat_write.active_uid = Some(uid.clone());
                        chat_write.opened_at = Some(
                            SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs(),
                        );
                    }
                }

                drop(layer_read);

                if let Some(layer) = &self.layer {
                    let layer_read = layer.read();
                    for (_, feature_id) in &self.features {
                        layer_read.update_feature(*feature_id);
                    }
                }

                map.redraw();

                return true;
            }
        }

        false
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

pub fn handle_map_click(ui: &eframe::egui::Ui, overlay: &OverlayHandle, map: &mut Map) {
    if !ui.input(|i| i.pointer.any_click()) {
        return;
    }

    if ui.ctx().is_pointer_over_area() {
        return;
    }

    let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else {
        return;
    };

    let map_rect = ui.max_rect();
    let screen_pt = Point2::new(
        (pos.x - map_rect.left()) as f64,
        (pos.y - map_rect.top()) as f64,
    );

    let overlay = overlay.read();
    let clicked = overlay
        .pli
        .read()
        .handle_bubble_click(map, screen_pt, &overlay.chat);

    if !clicked {
        overlay.chat.write().active_uid = None;
    }

    if clicked {
        map.redraw();
    }
}

pub struct BubbleClickHandler {
    pub overlay: OverlayHandle,
}

impl UserEventHandler for BubbleClickHandler {
    fn handle(&self, ev: &UserEvent, map: &mut Map) -> EventPropagation {
        match ev {
            UserEvent::ButtonReleased(MouseButton::Left, mouse_event) => {
                let screen_pos = mouse_event.screen_pointer_position;

                let overlay = self.overlay.read();

                let clicked =
                    overlay
                        .pli
                        .read()
                        .handle_bubble_click(map, screen_pos, &overlay.chat);

                if clicked {
                    map.redraw();
                    return EventPropagation::Stop;
                }
            }
            _ => {}
        }

        EventPropagation::Propagate
    }
}
