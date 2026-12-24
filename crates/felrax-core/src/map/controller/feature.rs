//! Feature handling for map controller.

use crate::{
    envelope::EnvelopeError,
    felrax_message::Feature,
    map::{
        MapError,
        controller::{ControllerResult, MapController},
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
        let _ = feature
            .geom
            .as_ref()
            .ok_or(EnvelopeError::MissingGeometry)?;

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
