use crate::map::{
    MapSymbolSize,
    renderer::{
        distance_to_screen_polygon,
        layers::{LayerRegistry, SelfMarkerLayer},
        symbols::arrow_point::{ArrowPointSymbol, heading_rad_to_idx},
    },
};
use galileo::{
    Map as GalileoMap,
    layer::{FeatureId, feature_layer::Feature},
};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geo::{Crs, NewGeoPoint, impls::GeoPoint2d},
    geometry::Geom,
};
use std::sync::{
    Arc,
    atomic::{AtomicU16, Ordering},
};

#[derive(Debug, Clone)]
pub struct SelfMarkerFeature {
    pub geom: Geom<Point2>,
}

impl Feature for SelfMarkerFeature {
    type Geom = Geom<Point2>;

    fn geometry(&self) -> &Self::Geom {
        &self.geom
    }
}

pub struct SelfMarkerRenderer {
    layer: Option<SelfMarkerLayer>,
    feature_id: Option<FeatureId>,
    heading_idx: Arc<AtomicU16>,
}

impl SelfMarkerRenderer {
    pub fn new() -> Self {
        Self {
            layer: None,
            feature_id: None,
            heading_idx: Arc::new(AtomicU16::new(0)),
        }
    }

    pub fn init_layer(&mut self, map: &mut GalileoMap, layers: &LayerRegistry) -> bool {
        if self.layer.is_some() {
            return false;
        }

        let size_px = MapSymbolSize::GpsMarker.physical_pixels(map);
        let symbol = ArrowPointSymbol::new(size_px, self.heading_idx.clone());

        let layer = layers.ensure_self_marker_layer(map, symbol);

        self.layer = Some(layer);

        true
    }

    pub fn update_position(&mut self, lat: f64, lon: f64, heading_rad: f64) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        self.heading_idx
            .store(heading_rad_to_idx(heading_rad), Ordering::Relaxed);

        let projected = Crs::EPSG3857
            .get_projection::<GeoPoint2d, Point2>()
            .and_then(|projection| projection.project(&GeoPoint2d::latlon(lat, lon)))
            .expect("failed to project lat/lon to map projection");

        let geom = Geom::Point(Point2::new(projected.x(), projected.y()));

        let mut layer = layer.write();

        match self.feature_id {
            Some(id) => {
                if let Some(feature) = layer.features_mut().get_mut(id) {
                    feature.geom = geom;
                }

                layer.update_feature(id);
            }

            None => {
                let id = layer.features_mut().add(SelfMarkerFeature { geom });

                layer.update_feature(id);
                self.feature_id = Some(id);
            }
        }

        true
    }

    pub fn invalidate(&mut self) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let Some(id) = self.feature_id else {
            return false;
        };

        layer.write().update_feature(id);

        true
    }

    pub fn hit_test(&self, map: &GalileoMap, screen_pos: Point2<f64>) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };
        let Some(feature_id) = self.feature_id else {
            return false;
        };
        let layer = layer.read();
        let Some(feature) = layer.features().get(feature_id) else {
            return false;
        };
        let Geom::Point(point) = feature.geom else {
            return false;
        };
        let Some(screen_anchor) = map.view().map_to_screen(point) else {
            return false;
        };

        let size = MapSymbolSize::GpsMarker.points() as f64;
        let angle =
            self.heading_idx.load(Ordering::Relaxed) as f64 * (std::f64::consts::TAU / 256.0);
        let (sin, cos) = angle.sin_cos();
        let polygon = [(0.0, -1.55), (1.05, 1.35), (0.0, 1.05), (-1.05, 1.35)].map(|(x, y)| {
            Point2::new(
                screen_anchor.x() + (x * cos - y * sin) * size,
                screen_anchor.y() + (x * sin + y * cos) * size,
            )
        });
        let distance = distance_to_screen_polygon(screen_pos, &polygon);

        if distance <= 2.0 {
            log::trace!(
                "Self-marker hit-test matched click={screen_pos:?}, anchor={screen_anchor:?}, distance={distance}"
            );
            true
        } else {
            false
        }
    }
}
