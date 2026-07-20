use crate::{
    felrax_message::{Pli, Point},
    map::{
        MapError, MapObjectInfo,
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

        let self_info = {
            let profile = self.profile.read();
            let pli = Pli {
                uid: profile.identity.uid.clone(),
                callsign: profile.identity.callsign.clone(),
                pos: Some(Point {
                    lat: gps.latitude,
                    lon: gps.longitude,
                }),
                ts: gps.timestamp,
            };

            MapObjectInfo::self_marker(
                pli,
                gps.timestamp,
                profile.identity.uid.clone(),
                profile.groups.active_send_groups(),
            )
        };
        self.map_state.read().object_info.write().upsert(self_info);

        if self.pli_report_due(gps.timestamp) {
            self.broadcast_pli(&gps);
        }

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
