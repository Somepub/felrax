//! GPS location integration for map controller.

use crate::felrax_message;
use crate::{
    felrax_message::{Pli, Point},
    map::{
        MapError, MapObjectInfo, RoutePointSource,
        controller::{ControllerResult, MapController},
        pli::PliLocationUpdate,
        renderer::{RenderEvent, RenderReceiver},
    },
    platform::gps::{GpsLocation, GpsOrigin},
    time::now_ts,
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
        if gps.origin == GpsOrigin::Device && !self.profile.read().settings.location_enabled {
            log::debug!("Ignoring device GPS update while device location is disabled");
            return Ok(ControllerResult::unchanged());
        }

        if gps.origin == GpsOrigin::Device {
            let device_override = self.profile.read().settings.manual_location_device_override;
            let manual_locked = !device_override
                && self
                    .map_state
                    .read()
                    .current_gps
                    .read()
                    .as_ref()
                    .is_some_and(|current| current.origin == GpsOrigin::Manual);
            if manual_locked {
                log::debug!("Ignoring device GPS update while manual position is locked");
                return Ok(ControllerResult::unchanged());
            }
        }

        if gps.origin == GpsOrigin::Device {
            self.map_state.read().set_manual_location_mode(false);
        }

        let mut gps = gps;
        if gps.origin == GpsOrigin::Device && gps.heading_deg.is_none() {
            gps.heading_deg = self
                .map_state
                .read()
                .current_gps
                .read()
                .as_ref()
                .filter(|current| current.origin == GpsOrigin::Device)
                .and_then(|current| current.heading_deg);
        }

        self.map_state.read().set_current_gps_cached(false);
        self.last_known_location.record(&gps);
        self.map_state.read().location_report.write().last_fix_at = Some(gps.timestamp);

        let manual_position_changed = {
            let state = self.map_state.read();
            state.current_gps.read().as_ref().is_some_and(|previous| {
                gps.origin == GpsOrigin::Manual
                    && previous.origin == GpsOrigin::Manual
                    && (previous.latitude != gps.latitude || previous.longitude != gps.longitude)
            })
        };
        if manual_position_changed {
            self.last_pli_broadcast_at = None;
        }

        {
            let state = self.map_state.read();
            *state.current_gps.write() = Some(gps.clone());
            let profile = self.profile.read();
            state.record_route_with_source(
                &PliLocationUpdate {
                    uid: profile.identity.uid.clone(),
                    callsign: profile.identity.callsign.clone(),
                    lat: gps.latitude,
                    lon: gps.longitude,
                    ts: gps.timestamp,
                    received_at: now_ts().seconds.max(0) as u64,
                    accuracy: (gps.accuracy.is_finite() && gps.accuracy > 0.0)
                        .then_some(gps.accuracy),
                    speed_mps: gps.speed,
                    course_degrees: gps.heading_deg,
                    provider: Some(gps.provider.label().to_owned()),
                    elapsed_realtime_ns: gps.elapsed_realtime_ns,
                    symbol: None,
                },
                RoutePointSource::Local,
            );
        }
        self.send_tak_pli_if_due(&gps);

        let envelope_size = if self.pli_report_due(&gps) {
            let now = now_ts().seconds.max(0) as u64;
            let state = self.map_state.read();
            let mut report = state.location_report.write();
            report.last_pli_queued_at = Some(now);
            report.last_pli_skip_reason = None;
            drop(report);
            drop(state);
            self.queue_pli(&gps);
            0
        } else {
            let reason = self.pli_skip_reason(&gps);
            let state = self.map_state.read();
            let mut report = state.location_report.write();
            let changed = report.last_pli_skip_reason.as_deref() != Some(reason);
            report.last_pli_skip_reason = Some(reason.to_owned());
            drop(report);
            drop(state);
            if changed {
                log::debug!("PLI not queued reason={reason}");
            }
            0
        };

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
                accuracy_m: (gps.accuracy.is_finite() && gps.accuracy > 0.0)
                    .then_some(gps.accuracy),
                speed_mps: gps.speed,
                provider: gps.provider.label().to_owned(),
                elapsed_realtime_ns: gps.elapsed_realtime_ns.unwrap_or_default(),
                course_degrees: gps.heading_deg,
                symbol_style: felrax_message::PliSymbolKind::from(profile.settings.pli_symbol.style)
                    as i32,
                symbol_sidc: Some(profile.settings.pli_symbol.milsymbol_builder.to_sidc()),
                symbol_icon: Some(
                    crate::map::PliSymbolAppearance::from(&profile.settings.pli_symbol)
                        .phosphor_icon,
                ),
            };
            let groups = profile
                .groups
                .active_location_groups()
                .into_iter()
                .map(|group| group.id)
                .collect::<Vec<_>>();
            MapObjectInfo::self_marker(
                pli,
                now_ts().seconds.max(0) as u64,
                profile.identity.uid.clone(),
                groups,
                envelope_size,
            )
        };
        self.map_state.read().object_info.write().upsert(self_info);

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

impl MapController {
    pub(crate) fn receive_heading(
        &mut self,
        map: &mut Map,
        heading_deg: f64,
    ) -> Result<ControllerResult, MapError> {
        let state = self.map_state.read();
        let Some(mut location) = state.current_gps.read().clone() else {
            return Ok(ControllerResult::unchanged());
        };
        if location.origin != GpsOrigin::Device {
            return Ok(ControllerResult::unchanged());
        }
        location.heading_deg = Some(heading_deg.rem_euclid(360.0));
        *state.current_gps.write() = Some(location.clone());
        drop(state);
        let render = self.renderer.write().render(
            map,
            &self.map_state,
            RenderEvent::SelfLocation(location),
        )?;
        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: render.map_changed,
        })
    }
}
