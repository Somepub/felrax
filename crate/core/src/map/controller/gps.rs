use galileo::Map;

use crate::{
    gps::GpsLocation,
    map::{
        controller::MapController,
        renderer::{RenderEvent, RenderReceiver as _, RenderResult},
    },
    plugin::PluginError,
};

pub trait GpsReceiver {
    fn receive_gps(&mut self, map: &mut Map, gps: GpsLocation)
    -> Result<RenderResult, PluginError>;
}

impl GpsReceiver for MapController {
    fn receive_gps(
        &mut self,
        map: &mut Map,
        gps: GpsLocation,
    ) -> Result<RenderResult, PluginError> {
        self.renderer
            .render(map, &self.overlay_state, RenderEvent::SelfLocation(gps))
    }
}
