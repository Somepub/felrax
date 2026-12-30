//! Self marker handling for map renderer.

use crate::map;
use crate::map::{
    MapSymbolSize,
    renderer::{
        hit_test::distance_to_screen_polygon,
        layers::{LayerRegistry, SelfMarkerLayer},
        symbols::arrow_point::{ArrowPointSymbol, heading_rad_to_idx, screen_arrow},
    },
};
use crate::ui_profile::{embedded_host, map_render_target_scale};
use galileo::{
    Map as GalileoMap,
    layer::{FeatureId, feature_layer::Feature},
};
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geometry::Geom,
};
use std::sync::{
    Arc,
    atomic::{AtomicU16, AtomicU32, Ordering},
};

const MIN_VISIBLE_MOVEMENT_PX: f64 = 0.5;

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

pub type SelfMarkerSelectionGeometry = (Point2, [(f32, f32); 4]);

pub struct SelfMarkerRenderer {
    pub(super) scale: f32,
    layer: Option<SelfMarkerLayer>,
    feature_id: Option<FeatureId>,
    heading_idx: Arc<AtomicU16>,
    size_px: Arc<AtomicU32>,
    playback_position: Option<Geom<Point2>>,
}

impl SelfMarkerRenderer {
    pub fn new() -> Self {
        Self {
            scale: 1.0,
            layer: None,
            feature_id: None,
            heading_idx: Arc::new(AtomicU16::new(0)),
            size_px: Arc::new(AtomicU32::new(0.0_f32.to_bits())),
            playback_position: None,
        }
    }

    pub fn init_layer(&mut self, map: &mut GalileoMap, layers: &LayerRegistry) -> bool {
        if self.layer.is_some() {
            return false;
        }

        let render_pixels = MapSymbolSize::GpsMarker.render_pixels(map) * self.scale;
        self.size_px
            .store(render_pixels.to_bits(), Ordering::Relaxed);
        log::debug!(
            "Self marker sizing points={} dpi={} target_scale={} texture_pixels={} embedded={}",
            MapSymbolSize::GpsMarker.display_points(),
            map.view().dpi_scale_factor(),
            map_render_target_scale(),
            render_pixels,
            embedded_host(),
        );
        let symbol = ArrowPointSymbol::new(self.size_px.clone(), self.heading_idx.clone());

        let layer = layers.ensure_self_marker_layer(map, symbol);

        self.layer = Some(layer);

        true
    }

    pub fn refresh_display_scale(&mut self, map: &GalileoMap) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        self.size_px.store(
            (MapSymbolSize::GpsMarker.render_pixels(map) * self.scale).to_bits(),
            Ordering::Relaxed,
        );
        layer.write().update_all_features();

        true
    }

    pub fn update_position(
        &mut self,
        map: &GalileoMap,
        lat: f64,
        lon: f64,
        heading_rad: Option<f64>,
    ) -> bool {
        let Some(layer) = &self.layer else {
            return false;
        };

        let heading_changed = heading_rad
            .filter(|value| value.is_finite())
            .map(heading_rad_to_idx)
            .is_some_and(|heading_idx| {
                self.heading_idx.swap(heading_idx, Ordering::Relaxed) != heading_idx
            });

        let geom = self
            .playback_position
            .clone()
            .unwrap_or_else(|| Geom::Point(map::lat_lon_to_web_mercator(lat, lon)));

        let mut layer = layer.write();

        match self.feature_id {
            Some(id) => {
                let position_changed = {
                    let Some(feature) = layer.features_mut().get_mut(id) else {
                        return false;
                    };
                    let changed =
                        feature.geom != geom && visible_movement(map, &feature.geom, &geom);
                    if changed {
                        feature.geom = geom.clone();
                    }
                    changed
                };

                if position_changed || heading_changed {
                    layer.update_feature(id);
                }

                position_changed || heading_changed
            }

            None => {
                let id = layer.features_mut().add(SelfMarkerFeature { geom });

                layer.update_feature(id);
                self.feature_id = Some(id);
                true
            }
        }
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

    pub fn set_position_if_present(&mut self, lat: f64, lon: f64) -> bool {
        let geom = Geom::Point(map::lat_lon_to_web_mercator(lat, lon));
        self.playback_position = Some(geom.clone());
        let Some(layer) = &self.layer else {
            return false;
        };
        let Some(id) = self.feature_id else {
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

    pub fn clear_position_override(&mut self, lat: f64, lon: f64) -> bool {
        self.playback_position = None;
        let Some(layer) = &self.layer else {
            return false;
        };
        let Some(id) = self.feature_id else {
            return false;
        };
        let mut layer = layer.write();
        let Some(feature) = layer.features_mut().get_mut(id) else {
            return false;
        };
        let geom = self
            .playback_position
            .clone()
            .unwrap_or_else(|| Geom::Point(map::lat_lon_to_web_mercator(lat, lon)));
        if feature.geom == geom {
            return false;
        }
        feature.geom = geom;
        layer.update_feature(id);
        true
    }

    pub fn selection_geometry(&self) -> Option<SelfMarkerSelectionGeometry> {
        self.try_selection_geometry().ok().flatten()
    }

    /// Returns an error while the layer is busy, and None when the marker is absent.
    pub fn try_selection_geometry(
        &self,
    ) -> Result<Option<SelfMarkerSelectionGeometry>, &'static str> {
        let (Some(layer), Some(id)) = (self.layer.as_ref(), self.feature_id) else {
            return Ok(None);
        };
        let layer = layer.try_read().ok_or("self marker layer is busy")?;
        let Some(feature) = layer.features().get(id) else {
            return Ok(None);
        };
        let Geom::Point(point) = feature.geom else {
            return Ok(None);
        };
        Ok(Some((
            point,
            screen_arrow(self.heading_idx.load(Ordering::Relaxed)),
        )))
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

        let size = f64::from(MapSymbolSize::GpsMarker.render_points() * self.scale);
        let polygon = screen_arrow(self.heading_idx.load(Ordering::Relaxed)).map(|(x, y)| {
            Point2::new(
                screen_anchor.x() + f64::from(x) * size,
                screen_anchor.y() + f64::from(y) * size,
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
