use galileo::Map;

use crate::{
    gps::GpsLocation,
    map::{
        controller::{ControllerResult, MapController},
        renderer::{RenderEvent, RenderReceiver as _},
    },
    plugin::PluginError,
};

pub trait GpsReceiver {
    fn receive_gps(
        &mut self,
        map: &mut Map,
        gps: GpsLocation,
    ) -> Result<ControllerResult, PluginError>;
}

impl GpsReceiver for MapController {
    fn receive_gps(
        &mut self,
        map: &mut Map,
        gps: GpsLocation,
    ) -> Result<ControllerResult, PluginError> {
        let r = self
            .renderer
            .render(map, &self.overlay_state, RenderEvent::SelfLocation(gps))?;
        Ok(ControllerResult::from_render(r))
    }
}
