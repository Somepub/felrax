mod draft_points;
mod events;
mod layers;
mod pli;
mod raster;
mod registry;
mod self_marker;
mod shape;
mod symbols;

use crate::{
    felrax_message::Feature as FeatureProto,
    map::{
        MapError,
        feature::{ShapeFeatureBuilder, feature_layer_kind},
        pli::PliLocationUpdate,
        state::MapStateHandle,
    },
    platform::gps::GpsLocation,
};
pub use draft_points::DraftPointRenderer;
pub use events::{FeatureSource, RenderEvent, RenderResult};
use galileo::{Map, layer::FeatureId};
use galileo_types::cartesian::Point2;
pub use layers::LayerRegistry;
use log::debug;
use parking_lot::RwLock;
pub use pli::PliRenderer;
pub use raster::{rasterize_symbol_rgba, rasterize_symbol_svg};
pub use registry::FeatureRegistry;
pub use self_marker::SelfMarkerRenderer;
pub use shape::{LayerType, ShapeFeature, ShapeStyle};
use std::sync::Arc;

pub trait RenderReceiver {
    fn render(
        &mut self,
        map: &mut Map,
        overlay: &MapStateHandle,
        event: RenderEvent,
    ) -> Result<RenderResult, MapError>;
}

pub struct MapRenderer {
    pub layers: LayerRegistry,
    pub self_marker: SelfMarkerRenderer,
    pub pli: PliRenderer,
    pub registry: FeatureRegistry,
    pub draft_points: DraftPointRenderer,
}

pub type RendererHandle = Arc<RwLock<MapRenderer>>;

impl Default for MapRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl MapRenderer {
    pub fn new() -> Self {
        Self {
            layers: LayerRegistry::new(),
            self_marker: SelfMarkerRenderer::new(),
            pli: PliRenderer::new(),
            registry: FeatureRegistry::new(),
            draft_points: DraftPointRenderer::default(),
        }
    }

    fn init_layers(&mut self, map: &mut Map) -> Result<RenderResult, MapError> {
        let mut result = RenderResult::unchanged();

        result.map_changed |= self.self_marker.init_layer(map, &mut self.layers);
        result.map_changed |= self.pli.init_layer(map, &mut self.layers);

        Ok(result)
    }

    fn render_self_location(&mut self, gps: GpsLocation) -> Result<RenderResult, MapError> {
        log::debug!(
            "render_self_location: lat={} lon={}",
            gps.latitude,
            gps.longitude
        );

        let changed = self.self_marker.update_position(
            gps.latitude,
            gps.longitude,
            gps.heading_deg.unwrap_or(0.0),
        );

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    fn render_feature(
        &mut self,
        map: &mut Map,
        feature: FeatureProto,
        _source: FeatureSource,
    ) -> Result<RenderResult, MapError> {
        let kind = feature_layer_kind(&feature)?;

        let registry_kind = match &kind {
            LayerType::Marker => LayerType::Marker,
            LayerType::Draw => LayerType::Draw,
        };

        let shape = ShapeFeatureBuilder::from_proto(feature.clone(), map)?;

        if let Some(existing) = self.registry.remove(&feature.uid) {
            self.remove_shape(map, existing.layer, existing.feature_id);
        }

        let id = self.add_shape(map, kind, shape);

        self.registry.insert(feature.uid.clone(), registry_kind, id);

        debug!("Rendered feature: {:?}", feature);

        Ok(RenderResult::map_changed())
    }

    fn render_pli_location(
        &mut self,
        overlay: &MapStateHandle,
        update: PliLocationUpdate,
    ) -> Result<RenderResult, MapError> {
        let record = {
            let overlay = overlay.read();
            let mut pli = overlay.pli.write();

            pli.upsert_location(&update)
        };

        let changed = self.pli.upsert_location(&update, &record);

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    fn set_pli_unread(
        &mut self,
        overlay: &MapStateHandle,
        uid: String,
        unread: bool,
    ) -> Result<RenderResult, MapError> {
        let state_changed = {
            let overlay = overlay.read();
            let mut pli = overlay.pli.write();

            pli.set_unread(&uid, unread)
        };

        let render_changed = self.pli.set_unread(&uid, unread);

        Ok(RenderResult {
            map_changed: state_changed || render_changed,
        })
    }

    fn tick_pli(&mut self, overlay: &MapStateHandle) -> Result<RenderResult, MapError> {
        let tick = {
            let overlay = overlay.read();
            let mut pli = overlay.pli.write();

            pli.tick()
        };

        let mut changed = false;

        for (uid, stale) in tick.stale_changed {
            changed |= self.pli.set_stale(&uid, stale);
        }

        for uid in tick.removed {
            changed |= self.pli.remove(&uid);
            overlay.read().object_info.write().remove(&uid);
        }

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    fn remove_feature(&mut self, map: &mut Map, uid: String) -> Result<RenderResult, MapError> {
        let Some(feature) = self.registry.remove(&uid) else {
            return Ok(RenderResult::unchanged());
        };

        let changed = self.remove_shape(map, feature.layer, feature.feature_id);

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    pub fn add_shape(
        &mut self,
        map: &mut Map,
        kind: LayerType,
        feature: ShapeFeature,
    ) -> FeatureId {
        let layer = match kind {
            LayerType::Marker => self.layers.ensure_marker_layer(map),
            LayerType::Draw => self.layers.ensure_draw_layer(map),
        };

        let id = {
            let mut layer = layer.write();

            layer.features_mut().add(feature)
        };

        layer.read().update_feature(id);
        map.redraw();

        id
    }

    pub fn remove_shape(&mut self, map: &mut Map, kind: LayerType, id: FeatureId) -> bool {
        let layer = match kind {
            LayerType::Marker => self.layers.ensure_marker_layer(map),
            LayerType::Draw => self.layers.ensure_draw_layer(map),
        };

        let mut layer = layer.write();

        layer.features_mut().remove(id);

        map.redraw();

        true
    }

    pub fn features_at_screen_position(
        &self,
        map: &mut Map,
        screen_position: Point2,
        self_uid: &str,
    ) -> Vec<String> {
        let mut hits = Vec::new();

        if self.self_marker.hit_test(map, screen_position) {
            log::info!("Selection hit-test matched self marker uid={self_uid}");
            hits.push(self_uid.to_owned());
        }

        for uid in self.pli.hit_test_all(map, screen_position) {
            log::info!("Selection hit-test matched PLI uid={uid}");
            if !hits.contains(&uid) {
                hits.push(uid);
            }
        }

        let Some(position) = map.view().screen_to_map(screen_position) else {
            log::warn!(
                "Selection hit-test could not convert screen position {screen_position:?} to map coordinates"
            );
            return hits;
        };
        let tolerance = map.view().resolution() * 7.0;

        if let Some(draw_layer) = self.layers.get_draw_layer() {
            let read = draw_layer.read();

            for (feature_id, _) in read.get_features_at(&position, tolerance) {
                if let Some(uid) = self.feature_uid(feature_id) {
                    log::info!("Selection hit-test matched draw feature uid={uid}");
                    if !hits.contains(&uid) {
                        hits.push(uid);
                    }
                }
            }
        }

        if let Some(marker_layer) = self.layers.get_marker_layer() {
            let read = marker_layer.read();

            for (feature_id, _) in read.get_features_at(&position, tolerance) {
                if let Some(uid) = self.feature_uid(feature_id) {
                    log::info!("Selection hit-test matched marker feature uid={uid}");
                    if !hits.contains(&uid) {
                        hits.push(uid);
                    }
                }
            }
        }

        if hits.is_empty() {
            log::info!(
                "Selection hit-test found no match at screen={screen_position:?}, map={position:?}, tolerance={tolerance}"
            );
        }

        hits
    }

    fn feature_uid(&self, feature_id: FeatureId) -> Option<String> {
        self.registry.all().find_map(|feature| {
            if feature.feature_id == feature_id {
                Some(feature.uid.clone())
            } else {
                None
            }
        })
    }
}

impl RenderReceiver for MapRenderer {
    fn render(
        &mut self,
        map: &mut Map,
        map_state: &MapStateHandle,
        event: RenderEvent,
    ) -> Result<RenderResult, MapError> {
        match event {
            RenderEvent::InitLayers => self.init_layers(map),

            RenderEvent::SelfLocation(gps) => self.render_self_location(gps),

            RenderEvent::AddFeature { feature, source } => {
                self.render_feature(map, feature, source)
            }

            RenderEvent::RemoveFeature { uid } => self.remove_feature(map, uid),

            RenderEvent::PliLocation(update) => self.render_pli_location(map_state, update),

            RenderEvent::SetPliUnread { uid, unread } => {
                self.set_pli_unread(map_state, uid, unread)
            }

            RenderEvent::TickPli => self.tick_pli(map_state),

            RenderEvent::SetDraftPoints { points } => {
                let changed = self.draft_points.set_points(map, &mut self.layers, points);

                Ok(RenderResult {
                    map_changed: changed,
                })
            }

            RenderEvent::ClearDraftPoints => {
                let changed = self.draft_points.clear(map, &mut self.layers);

                Ok(RenderResult {
                    map_changed: changed,
                })
            }
        }
    }
}
