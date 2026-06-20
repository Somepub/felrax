use galileo::Map as GalileoMap;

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
        map: &mut GalileoMap,
        gps: GpsLocation,
    ) -> Result<ControllerResult, PluginError>;
}

impl GpsReceiver for MapController {
    fn receive_gps(
        &mut self,
        map: &mut GalileoMap,
        gps: GpsLocation,
    ) -> Result<ControllerResult, PluginError> {
        let result =
            self.renderer
                .render(map, &self.overlay_state, RenderEvent::SelfLocation(gps))?;

        Ok(ControllerResult {
            map_changed: result.map_changed,
            ui_changed: result.map_changed,
        })
    }
}
