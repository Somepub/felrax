use galileo::Map;

use crate::{gps::GpsLocation, map::controller::MapController, plugin::PluginError};

pub trait GpsReceiver {
    fn receive_gps(&mut self, map: &mut Map, gps: GpsLocation) -> Result<(), PluginError>;
}

impl GpsReceiver for MapController {
    fn receive_gps(&mut self, _map: &mut Map, gps: GpsLocation) -> Result<(), PluginError> {
        let self_marker = {
            let overlay = self.overlay_state.read();
            overlay.self_marker.clone()
        };

        self_marker.write().update_my_position(
            gps.latitude,
            gps.longitude,
            gps.heading_deg.unwrap_or(0.0),
        );

        Ok(())
    }
}
