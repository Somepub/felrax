use crate::{
    map::{
        controller::{ControllerResult, MapController},
        renderer::{RenderEvent, RenderReceiver},
    },
    platform::gps::GpsLocation,
    plugin::PluginError,
};
use galileo::Map;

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
        {
            let mut overlay = self.overlay.write();
            overlay.current_gps = Some(gps.clone());
        }

        let render = self
            .renderer
            .render(map, &self.overlay, RenderEvent::SelfLocation(gps))?;

        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: render.map_changed,
        })
    }
}
