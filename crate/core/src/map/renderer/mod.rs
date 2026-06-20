mod events;
mod feature;

pub mod layers;
pub mod pli;
pub mod self_marker;
pub mod symbols;

use egui::ahash::{HashMap, HashMapExt as _};
pub use events::{FeatureSource, RenderEvent, RenderResult};
use galileo::Map as GalileoMap;
use galileo::layer::FeatureId;

use crate::{
    felrax_message::Feature as FeatureProto,
    gps::GpsLocation,
    map::{
        pli::PliLocationUpdate,
        renderer::{
            feature::{ShapeFeatureBuilder, feature_layer_kind},
            layers::LayerRegistry,
            pli::PliRenderer,
            self_marker::SelfMarkerRenderer,
        },
        shape::{LayerType, ShapeFeature},
        state::OverlayHandle,
    },
    plugin::PluginError,
};

pub trait RenderReceiver {
    fn render(
        &mut self,
        map: &mut GalileoMap,
        overlay: &OverlayHandle,
        event: RenderEvent,
    ) -> Result<RenderResult, PluginError>;
}

pub struct MapRenderer {
    pub layers: LayerRegistry,
    pub self_marker: SelfMarkerRenderer,
    pub pli: PliRenderer,
    feature_index: HashMap<String, (LayerType, FeatureId)>,
}

impl MapRenderer {
    pub fn new() -> Self {
        Self {
            layers: LayerRegistry::new(),
            self_marker: SelfMarkerRenderer::new(),
            pli: PliRenderer::new(),
            feature_index: HashMap::new(),
        }
    }

    pub fn add_shape(
        &self,
        map: &mut GalileoMap,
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

        id
    }

    pub fn remove_shape(&self, map: &mut GalileoMap, kind: LayerType, id: FeatureId) -> bool {
        let layer = match kind {
            LayerType::Marker => self.layers.ensure_marker_layer(map),
            LayerType::Draw => self.layers.ensure_draw_layer(map),
        };

        let mut layer = layer.write();
        layer.features_mut().remove(id);

        map.redraw();

        true
    }

    fn init_layers(&mut self, map: &mut GalileoMap) -> Result<RenderResult, PluginError> {
        let mut result = RenderResult::unchanged();

        result.map_changed |= self.self_marker.init_layer(map, &self.layers);
        result.map_changed |= self.pli.init_layer(map, &self.layers);

        Ok(result)
    }

    fn render_self_location(&mut self, gps: GpsLocation) -> Result<RenderResult, PluginError> {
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
        map: &mut GalileoMap,
        feature: FeatureProto,
        _source: FeatureSource,
    ) -> Result<RenderResult, PluginError> {
        let kind = feature_layer_kind(&feature)?;

        let shape = ShapeFeatureBuilder::from_proto(feature.clone(), map)?;

        let id = self.add_shape(map, kind, shape);

        self.feature_index.insert(feature.uid.clone(), (kind, id));

        log::debug!("Rendered feature uid={} id={:?}", feature.uid, id,);

        Ok(RenderResult::map_changed())
    }

    fn remove_feature_by_uid(
        &mut self,
        map: &mut GalileoMap,
        uid: String,
    ) -> Result<RenderResult, PluginError> {
        let Some((kind, id)) = self.feature_index.remove(&uid) else {
            return Ok(RenderResult::unchanged());
        };

        let changed = self.remove_shape(map, kind, id);

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    fn render_pli_location(
        &mut self,
        overlay: &OverlayHandle,
        update: PliLocationUpdate,
    ) -> Result<RenderResult, PluginError> {
        let record = {
            let overlay_read = overlay.read();
            let mut pli_state = overlay_read.pli.write();

            pli_state.upsert_location(&update)
        };

        let changed = self.pli.upsert_location(&update, &record);

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    fn set_pli_unread(
        &mut self,
        overlay: &OverlayHandle,
        uid: String,
        unread: bool,
    ) -> Result<RenderResult, PluginError> {
        let state_changed = {
            let overlay_read = overlay.read();
            let mut pli_state = overlay_read.pli.write();

            pli_state.set_unread(&uid, unread)
        };

        let render_changed = self.pli.set_unread(&uid, unread);

        Ok(RenderResult {
            map_changed: state_changed || render_changed,
        })
    }

    fn tick_pli(&mut self, overlay: &OverlayHandle) -> Result<RenderResult, PluginError> {
        let tick = {
            let overlay_read = overlay.read();
            let mut pli_state = overlay_read.pli.write();

            pli_state.tick()
        };

        let mut changed = false;

        for (uid, stale) in tick.stale_changed {
            changed |= self.pli.set_stale(&uid, stale);
        }

        for uid in tick.removed {
            changed |= self.pli.remove(&uid);
        }

        Ok(RenderResult {
            map_changed: changed,
        })
    }

    pub fn invalidate_pli(&self) -> bool {
        self.pli.invalidate_all()
    }
}

impl RenderReceiver for MapRenderer {
    fn render(
        &mut self,
        map: &mut GalileoMap,
        overlay: &OverlayHandle,
        event: RenderEvent,
    ) -> Result<RenderResult, PluginError> {
        match event {
            RenderEvent::InitLayers => self.init_layers(map),

            RenderEvent::SelfLocation(gps) => self.render_self_location(gps),

            RenderEvent::AddFeature { feature, source } => {
                self.render_feature(map, feature, source)
            }

            RenderEvent::RemoveFeature { uid } => self.remove_feature_by_uid(map, uid),

            RenderEvent::PliLocation(update) => self.render_pli_location(overlay, update),

            RenderEvent::SetPliUnread { uid, unread } => self.set_pli_unread(overlay, uid, unread),

            RenderEvent::TickPli => self.tick_pli(overlay),
        }
    }
}
