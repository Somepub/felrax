use crate::{
    map::{
        MapError,
        controller::{ControllerResult, MapController},
        renderer::{RenderEvent, RenderReceiver},
    },
    platform::gps::GpsLocation,
};
use galileo::Map;

pub trait GpsReceiver {
    fn receive_gps(
        &mut self,
        map: &mut Map,
        gps: GpsLocation,
    ) -> Result<ControllerResult, MapError>;
}

impl GpsReceiver for MapController {
    fn receive_gps(
        &mut self,
        map: &mut Map,
        gps: GpsLocation,
    ) -> Result<ControllerResult, MapError> {
        {
            let state = self.map_state.read();
            *state.current_gps.write() = Some(gps.clone());
        }

        self.broadcast_pli(&gps);

        let render =
            self.renderer
                .write()
                .render(map, &self.map_state, RenderEvent::SelfLocation(gps))?;

        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: render.map_changed,
        })
    }
}
