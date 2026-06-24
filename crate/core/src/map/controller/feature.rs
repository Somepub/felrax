use crate::{
    envelope::EnvelopeError,
    felrax_message::{Feature, feature::Geom},
    map::{
        MapError,
        controller::{ControllerResult, MapController},
        pli::PliLocationUpdate,
        renderer::{FeatureSource, RenderEvent, RenderReceiver},
    },
};
use galileo::Map;

pub trait FeatureReceiver {
    fn receive_feature(
        &mut self,
        map: &mut Map,
        feature: Feature,
        local: bool,
    ) -> Result<ControllerResult, MapError>;

    fn remove_feature(
        &mut self,
        map: &mut Map,
        uid: String,
        local: bool,
    ) -> Result<ControllerResult, MapError>;
}

impl FeatureReceiver for MapController {
    fn receive_feature(
        &mut self,
        map: &mut Map,
        feature: Feature,
        local: bool,
    ) -> Result<ControllerResult, MapError> {
        match feature.geom.clone().ok_or(EnvelopeError::MissingGeometry)? {
            Geom::Pli(pli) => {
                let pos = feature.pos.ok_or(EnvelopeError::MissingPosition)?;

                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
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
                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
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
    ) -> Result<ControllerResult, MapError> {
        let render = self.renderer.write().render(
            map,
            &self.map_state,
            RenderEvent::RemoveFeature { uid },
        )?;

        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: render.map_changed,
        })
    }
}
