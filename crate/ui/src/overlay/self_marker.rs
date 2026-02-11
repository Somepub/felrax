use galileo::Map;
use galileo::layer::FeatureId;

use galileo_types::cartesian::{CartesianPoint2d as _, Point2};
use galileo_types::geo::{Crs, NewGeoPoint};

use galileo_types::geo::impls::GeoPoint2d;
use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU16, Ordering};

use crate::overlay::layer::{LayerManager, SelfMarkerLayer};
use crate::overlay::screen_points_to_symbol_diameter_px;
use crate::symbols::arrow_point::{ArrowPointSymbol, heading_rad_to_idx};

pub struct SelfMarker {
    marker_layer: Option<SelfMarkerLayer>,
    my_feature_id: Option<FeatureId>,
    heading_idx: Arc<AtomicU16>,
    outline_enabled: Arc<AtomicBool>,
}

pub type SelfMarkerRef = Arc<RwLock<SelfMarker>>;

impl SelfMarker {
    pub fn new() -> Self {
        Self {
            marker_layer: None,
            my_feature_id: None,
            heading_idx: Arc::new(AtomicU16::new(0)),
            outline_enabled: Arc::new(AtomicBool::new(true)),
        }
    }

    pub fn init_layer(&mut self, map: &mut Map, manager: &LayerManager) {
        if self.marker_layer.is_some() {
            return;
        }

        #[cfg(not(target_os = "android"))]
        let symbol_diameter_points = 9.0;
        #[cfg(target_os = "android")]
        let symbol_diameter_points = 6.5;

        let size_px = screen_points_to_symbol_diameter_px(map, symbol_diameter_points);

        let symbol = ArrowPointSymbol::new(size_px, self.heading_idx.clone());

        let registered = manager.set_self_marker_layer(map, symbol);
        self.marker_layer = Some(registered);
    }

    pub fn update_my_position(&mut self, lat: f64, lon: f64, heading_rad: f64) {
        let Some(layer) = &self.marker_layer else {
            return;
        };

        self.heading_idx
            .store(heading_rad_to_idx(heading_rad), Ordering::Relaxed);

        let projected = Crs::EPSG3857
            .get_projection::<GeoPoint2d, Point2>()
            .and_then(|proj| proj.project(&GeoPoint2d::latlon(lat, lon)))
            .expect("failed to project lat/lon to map projection");

        let x = projected.x();
        let y = projected.y();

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
        let Some(layer) = &self.marker_layer else {
            return;
        };
        let Some(id) = self.my_feature_id else { return };

        layer.write().update_feature(FeatureId::from(id));
    }

    pub fn set_outline_enabled(&mut self, enabled: bool) -> bool {
        let changed = self.outline_enabled.swap(enabled, Ordering::Relaxed) != enabled;
        if changed {
            self.invalidate();
        }
        changed
    }
}
