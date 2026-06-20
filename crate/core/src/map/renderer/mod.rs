mod events;

pub use events::{FeatureSource, RenderEvent, RenderResult};

use galileo::Map;
use galileo::layer::FeatureId;
use log::debug;

use crate::{
    felrax_message::{Feature as FeatureProto, feature::Geom},
    map::{LayerType, OverlayHandle, ShapeFeature, layer::LayerManager},
    plugin::PluginError,
};

pub trait RenderReceiver {
    fn render(
        &mut self,
        map: &mut Map,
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

    pub fn add_shape(&self, map: &mut Map, kind: LayerType, feature: ShapeFeature) -> FeatureId {
        let layer = match kind {
            LayerType::Marker => self.layer_manager.set_marker_layer(map),
            LayerType::Draw => self.layer_manager.set_draw_layer(map),
        };

        let id = {
            let mut layer = layer.write();
            layer.features_mut().add(feature)
        };

        layer.read().update_feature(id);
        id
    }

    pub fn remove_shape(&self, map: &mut Map, kind: LayerType, id: FeatureId) {
        let layer = match kind {
            LayerType::Marker => self.layer_manager.set_marker_layer(map),
            LayerType::Draw => self.layer_manager.set_draw_layer(map),
        };

        let mut layer = layer.write();
        layer.features_mut().remove(id);

        map.redraw();
    }

    fn render_feature(
        &mut self,
        map: &mut Map,
        overlay: &OverlayHandle,
        feature: FeatureProto,
    ) -> Result<RenderResult, PluginError> {
        debug!(
            "Render feature: {} {:?}",
            feature.uid,
            feature.geom.as_ref()
        );

        match feature.geom.clone().ok_or(PluginError::MissingGeom)? {
            Geom::Pli(pli) => {
                let pos = feature.pos.ok_or(PluginError::MissingPos)?;

                self.render(
                    map,
                    overlay,
                    RenderEvent::UpsertPli {
                        uid: feature.uid,
                        callsign: pli.callsign,
                        lat: pos.lat,
                        lon: pos.lon,
                        ts: pli.ts,
                    },
                )
            }

            _ => {
                let shape = ShapeFeature::try_from((feature.clone(), &*map))?;
                let kind = feature_layer_kind(&feature)?;
                let id = self.add_shape(map, kind, shape);

                debug!("Rendered feature uid={} id={:?}", feature.uid, id);

                Ok(RenderResult::map_changed())
            }
        }
    }
}

impl RenderReceiver for MapRenderer {
    fn render(
        &mut self,
        map: &mut Map,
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

            RenderEvent::AddFeature { feature, source: _ } => {
                self.render_feature(map, overlay, feature)
            }

            RenderEvent::RemoveFeature { uid: _ } => {
                // TODO:
                // To remove by uid cleanly, you need a uid -> FeatureId index.
                // Your current remove_shape takes a FeatureId, not a uid.
                Ok(RenderResult::unchanged())
            }

            RenderEvent::UpsertPli {
                uid,
                callsign,
                lat,
                lon,
                ts,
            } => {
                let pli = {
                    let overlay_read = overlay.read();
                    overlay_read.pli.clone()
                };

                pli.write().update_from_proto(uid, callsign, lat, lon, ts);

                Ok(RenderResult::map_changed())
            }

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

pub fn feature_layer_kind(feature: &FeatureProto) -> Result<LayerType, PluginError> {
    match feature.geom.as_ref() {
        Some(Geom::Dot(_)) => Ok(LayerType::Marker),
        Some(Geom::Milsymbol(_)) => Ok(LayerType::Marker),

        Some(Geom::Rectangle(_)) => Ok(LayerType::Draw),
        Some(Geom::Circle(_)) => Ok(LayerType::Draw),
        Some(Geom::Text(_)) => Ok(LayerType::Draw),

        None => Err(PluginError::MissingGeom),

        Some(_) => todo!("unsupported geom type"),
    }
}
