use crate::{
    felrax_message::{Feature, feature::Geom},
    map::{
        controller::{ControllerResult, MapController},
        pli::PliLocationUpdate,
        renderer::{FeatureSource, RenderEvent, RenderReceiver},
    },
    plugin::PluginError,
};
use galileo::Map;

pub trait FeatureReceiver {
    fn receive_feature(
        &mut self,
        map: &mut Map,
        feature: Feature,
        local: bool,
    ) -> Result<ControllerResult, PluginError>;

    fn remove_feature(
        &mut self,
        map: &mut Map,
        uid: String,
        local: bool,
    ) -> Result<ControllerResult, PluginError>;
}

impl FeatureReceiver for MapController {
    fn receive_feature(
        &mut self,
        map: &mut Map,
        feature: Feature,
        local: bool,
    ) -> Result<ControllerResult, PluginError> {
        match feature.geom.clone().ok_or(PluginError::MissingGeom)? {
            Geom::Pli(pli) => {
                let pos = feature.pos.ok_or(PluginError::MissingPos)?;

                let render = self.renderer.render(
                    map,
                    &self.overlay,
                    RenderEvent::PliLocation(PliLocationUpdate {
                        uid: feature.uid,
                        callsign: pli.callsign,
                        lat: pos.lat,
                        lon: pos.lon,
                        ts: pli.ts,
                    }),
                )?;

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: render.map_changed,
                })
            }

            _ => {
                let render = self.renderer.render(
                    map,
                    &self.overlay,
                    RenderEvent::AddFeature {
                        feature,
                        source: if local {
                            FeatureSource::Local
                        } else {
                            FeatureSource::Remote
                        },
                    },
                )?;

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: render.map_changed,
                })
            }
        }
    }

    fn remove_feature(
        &mut self,
        map: &mut Map,
        uid: String,
        _local: bool,
    ) -> Result<ControllerResult, PluginError> {
        let render =
            self.renderer
                .render(map, &self.overlay, RenderEvent::RemoveFeature { uid })?;

        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: render.map_changed,
        })
    }
}
