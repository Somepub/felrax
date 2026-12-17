use super::super::{ControllerResult, Feature, GpsLocation, GpsOrigin, MapController, Pli};
use crate::{
    felrax_message,
    map::{PliSymbolAppearance, TakDeliveryDestination},
    tak::{self, TAK_BROADCAST_GROUP},
    time::now_ts,
};
impl MapController {
    pub(crate) fn send_tak(&self, cot: Option<String>) {
        let Some(cot) = cot else {
            return;
        };
        if let Some(forwarder) = self.tak_forwarder.as_ref() {
            let _ = forwarder.send(tak::TakOutboundMessage {
                cot,
                server_ids: None,
                group_name: None,
                all_active_groups: false,
            });
        }
    }

    pub(crate) fn send_tak_to_servers(&self, cot: Option<String>, server_ids: &[String]) -> bool {
        let (Some(cot), Some(forwarder)) = (cot, self.tak_forwarder.as_ref()) else {
            return false;
        };
        let mut server_ids = server_ids.to_vec();
        server_ids.sort_unstable();
        server_ids.dedup();
        !server_ids.is_empty()
            && forwarder
                .send(tak::TakOutboundMessage {
                    cot,
                    server_ids: Some(server_ids),
                    group_name: None,
                    all_active_groups: false,
                })
                .is_ok()
    }

    pub(crate) fn send_tak_to_server_group(
        &self,
        cot: String,
        server_id: &str,
        group: &str,
    ) -> bool {
        let Some(forwarder) = self.tak_forwarder.as_ref() else {
            return false;
        };
        forwarder
            .send(tak::TakOutboundMessage {
                cot,
                server_ids: Some(vec![server_id.to_owned()]),
                group_name: Some(group.to_owned()),
                all_active_groups: false,
            })
            .is_ok()
    }

    pub(super) fn send_tak_to_active_groups(
        &self,
        cot: String,
        server_ids: &[String],
        group_name: Option<&str>,
    ) -> bool {
        let Some(forwarder) = self.tak_forwarder.as_ref() else {
            return false;
        };
        let mut server_ids = server_ids.to_vec();
        server_ids.sort_unstable();
        server_ids.dedup();
        !server_ids.is_empty()
            && forwarder
                .send(tak::TakOutboundMessage {
                    cot,
                    server_ids: Some(server_ids),
                    group_name: group_name.map(str::to_owned),
                    all_active_groups: true,
                })
                .is_ok()
    }

    pub(crate) fn send_tak_feature_to_servers(
        &self,
        feature: &Feature,
        server_ids: &[String],
    ) -> bool {
        let identity = self.profile.read().identity.clone();
        self.send_tak_to_servers(
            tak::encode_feature_with_sender(
                feature,
                now_ts().seconds.max(0) as u64,
                &identity.uid,
                &identity.callsign,
            ),
            server_ids,
        )
    }

    pub(crate) fn send_tak_feature_to_destinations(
        &self,
        feature: &Feature,
        destinations: &[TakDeliveryDestination],
    ) -> bool {
        let identity = self.profile.read().identity.clone();
        let Some(cot) = tak::encode_feature_with_sender(
            feature,
            now_ts().seconds.max(0) as u64,
            &identity.uid,
            &identity.callsign,
        ) else {
            return false;
        };
        let mut sent = false;
        for destination in destinations {
            if let Some(group_name) = destination.group_name.as_deref() {
                sent |=
                    self.send_tak_to_server_group(cot.clone(), &destination.server_id, group_name);
            } else {
                sent |= self.send_tak_to_server_group(
                    cot.clone(),
                    &destination.server_id,
                    TAK_BROADCAST_GROUP,
                );
            }
        }
        sent
    }

    pub(in crate::map::controller) fn send_tak_pli_if_due(&mut self, gps: &GpsLocation) {
        let (enabled, interval, configured_servers) = {
            let profile = self.profile.read();
            (
                profile.settings.location_enabled,
                profile.settings.location_interval_seconds().max(1) as u64,
                profile
                    .settings
                    .tak_servers
                    .iter()
                    .filter(|server| {
                        server.enabled && server.send_to_tak && server.send_location_to_tak
                    })
                    .map(|server| server.id.clone())
                    .collect::<Vec<_>>(),
            )
        };
        if !enabled {
            return;
        }
        let now = now_ts().seconds.max(0) as u64;
        let server_ids = configured_servers
            .into_iter()
            .filter(|server_id| self.connected_tak_servers.contains(server_id))
            .filter(|server_id| {
                self.last_tak_pli_broadcast_at
                    .get(server_id)
                    .is_none_or(|last| now.saturating_sub(*last) >= interval)
            })
            .collect::<Vec<_>>();
        if server_ids.is_empty() {
            return;
        }
        let mut report_location = gps.clone();
        if report_location.origin == GpsOrigin::Manual {
            report_location.timestamp = now;
        } else if now.saturating_sub(report_location.timestamp) > 40 {
            return;
        }
        let Some(cot) = self.encode_tak_pli(&report_location) else {
            return;
        };
        if self.send_tak_to_active_groups(cot, &server_ids, None) {
            for server_id in server_ids {
                self.last_tak_pli_broadcast_at.insert(server_id, now);
            }
        }
    }

    fn encode_tak_pli(&self, gps: &GpsLocation) -> Option<String> {
        let profile = self.profile.read();
        let stale_after_secs = u64::from(profile.settings.location_interval_seconds())
            .max(profile.settings.location_max_silence_seconds())
            .saturating_add(10)
            .max(40);
        let pli = Pli {
            uid: profile.identity.uid.clone(),
            callsign: profile.identity.callsign.clone(),
            pos: Some(felrax_message::Point {
                lat: gps.latitude,
                lon: gps.longitude,
            }),
            ts: gps.timestamp,
            accuracy_m: (gps.accuracy.is_finite() && gps.accuracy > 0.0).then_some(gps.accuracy),
            speed_mps: gps.speed,
            provider: gps.provider.label().to_owned(),
            elapsed_realtime_ns: gps.elapsed_realtime_ns.unwrap_or_default(),
            course_degrees: gps.heading_deg,
            symbol_style: felrax_message::PliSymbolKind::from(profile.settings.pli_symbol.style)
                as i32,
            symbol_sidc: Some(profile.settings.pli_symbol.milsymbol_builder.to_sidc()),
            symbol_icon: Some(
                PliSymbolAppearance::from(&profile.settings.pli_symbol).phosphor_icon,
            ),
        };
        tak::encode_pli_with_stale(&pli, stale_after_secs)
    }

    pub(crate) fn on_tak_server_connected(&mut self, server_id: &str) -> ControllerResult {
        let now = now_ts().seconds.max(0) as u64;
        if self
            .last_tak_pli_broadcast_at
            .get(server_id)
            .is_some_and(|last| now.saturating_sub(*last) > 40)
        {
            self.last_tak_pli_broadcast_at.remove(server_id);
        }
        self.connected_tak_servers.insert(server_id.to_owned());
        let current_location = {
            let state = self.map_state.read();
            (!state.is_current_gps_cached())
                .then(|| state.current_gps.read().clone())
                .flatten()
        };
        if let Some(location) = current_location.as_ref() {
            self.send_tak_pli_if_due(location);
        }
        ControllerResult::unchanged()
    }

    pub(crate) fn on_tak_server_disconnected(&mut self, server_id: &str) {
        self.connected_tak_servers.remove(server_id);
    }
}
