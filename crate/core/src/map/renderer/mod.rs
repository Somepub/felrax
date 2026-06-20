mod events;
mod feature;

pub use events::{FeatureSource, PliLocationUpdate, RenderEvent, RenderResult};

use galileo::Map as GalileoMap;
use galileo::layer::FeatureId;

use crate::{
    felrax_message::{Feature as FeatureProto, feature::Geom},
    map::{
        LayerType, OverlayHandle, ShapeFeature,
        layer::LayerManager,
        renderer::feature::{ShapeFeatureBuilder, feature_layer_kind},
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

#[derive(Clone)]
pub struct MapRenderer {
    pub layer_manager: LayerManager,
}

impl MapRenderer {
    pub fn new(layer_manager: LayerManager) -> Self {
        Self { layer_manager }
    }

    pub fn add_shape(
        &self,
        map: &mut GalileoMap,
        kind: LayerType,
        feature: ShapeFeature,
    ) -> FeatureId {
        let layer = match kind {
            LayerType::Marker => self.layer_manager.marker_layer(map),
            LayerType::Draw => self.layer_manager.draw_layer(map),
        };

        let id = {
            let mut layer = layer.write();
            layer.features_mut().add(feature)
        };

        layer.read().update_feature(id);
        id
    }

    pub fn remove_shape(&self, map: &mut GalileoMap, kind: LayerType, id: FeatureId) {
        let layer = match kind {
            LayerType::Marker => self.layer_manager.marker_layer(map),
            LayerType::Draw => self.layer_manager.draw_layer(map),
        };

        let mut layer = layer.write();
        layer.features_mut().remove(id);

        map.redraw();
    }

    fn render_feature(
        &mut self,
        map: &mut GalileoMap,
        feature: FeatureProto,
    ) -> Result<RenderResult, PluginError> {
        if matches!(feature.geom.as_ref(), Some(Geom::Pli(_))) {
            // PLI is not a generic ShapeFeature.
            // It has its own PLI layer and uid-based insert/update behavior.
            return Ok(RenderResult::unchanged());
        }

        let kind = feature_layer_kind(&feature)?;

        let shape = ShapeFeatureBuilder::from_proto(feature.clone(), map)?;

        let id = self.add_shape(map, kind, shape);

        log::debug!("Rendered feature uid={} id={:?}", feature.uid, id,);

        Ok(RenderResult::map_changed())
    }

    fn render_pli_location(
        &mut self,
        overlay: &OverlayHandle,
        update: PliLocationUpdate,
    ) -> Result<RenderResult, PluginError> {
        let pli = {
            let overlay_read = overlay.read();
            overlay_read.pli.clone()
        };

        pli.write().update_from_proto(
            update.uid,
            update.callsign,
            update.lat,
            update.lon,
            update.ts,
        );

        Ok(RenderResult::map_changed())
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
            RenderEvent::InitLayers => {
                let (self_marker, pli) = {
                    let overlay_read = overlay.read();

                    (overlay_read.self_marker.clone(), overlay_read.pli.clone())
                };

                self_marker.write().init_layer(map, &self.layer_manager);

                pli.write().init_layer(map, &self.layer_manager);

                Ok(RenderResult::map_changed())
            }

            RenderEvent::SelfLocation(gps) => {
                let self_marker = {
                    let overlay_read = overlay.read();
                    overlay_read.self_marker.clone()
                };

                self_marker.write().update_my_position(
                    gps.latitude,
                    gps.longitude,
                    gps.heading_deg.unwrap_or(0.0),
                );

                Ok(RenderResult::map_changed())
            }

            RenderEvent::AddFeature { feature, source: _ } => self.render_feature(map, feature),

            RenderEvent::RemoveFeature { uid: _ } => {
                // TODO:
                // Need uid -> FeatureId index before remove-by-uid works.
                Ok(RenderResult::unchanged())
            }

            RenderEvent::PliLocation(update) => self.render_pli_location(overlay, update),

            RenderEvent::SetPliUnread { uid, unread } => {
                let pli = {
                    let overlay_read = overlay.read();
                    overlay_read.pli.clone()
                };

                let changed = pli.write().set_unread(&uid, unread);

                Ok(RenderResult {
                    map_changed: changed,
                })
            }

            RenderEvent::TickPli => {
                let pli = {
                    let overlay_read = overlay.read();
                    overlay_read.pli.clone()
                };

                let changed = pli.write().tick();

                Ok(RenderResult {
                    map_changed: changed,
                })
            }
        }
    }
}
