//! State persistence for map controller.

use super::{
    ControllerResult, FeatureSource, GpsLocation, GroupId, LocalMapCheckpointStore,
    LocalPersistenceSnapshot, Map, MapController, MapError, MapObjectInfo, MapObjectPayload,
    PliFreshness, PliLocationUpdate, RenderEvent, feature_kind, now_ts, prepare_local_restore,
    short_id,
};
use crate::map;
use crate::map::renderer::RenderReceiver as _;

#[derive(Debug, Clone)]
pub(crate) struct RestoredMapObject {
    pub object_id: String,
    pub kind: String,
    pub sender_uid: String,
    pub groups: Vec<GroupId>,
    pub encoded_size: usize,
    pub updated_at: u64,
    pub received_at: Option<u64>,
    pub position: Option<(f64, f64)>,
    pub callsign: Option<String>,
}

impl MapController {
    pub fn initialize(&mut self, map: &mut Map) -> Result<(), MapError> {
        self.renderer
            .write()
            .render(map, &self.map_state, RenderEvent::InitLayers)?;
        if let Some(location) = self.last_known_location.location() {
            let state = self.map_state.read();
            *state.current_gps.write() = Some(location.clone());
            state.set_current_gps_cached(true);
            drop(state);
            self.renderer.write().render(
                map,
                &self.map_state,
                RenderEvent::SelfLocation(location.clone()),
            )?;
            log::debug!(
                "Restored last-known self location for display timestamp={} (stale until live fix)",
                location.timestamp
            );
        }

        Ok(())
    }

    pub fn has_local_restore(&self) -> bool {
        !self.local_restore.is_empty() || self.local_map_store.has_restored_objects_pending()
    }

    pub fn flush_local_store(&self) {
        self.local_map_store.poll_flush();
    }

    pub(crate) fn set_local_map_runtime_waker(&self, wake_tx: crossbeam_channel::Sender<()>) {
        self.local_map_store.set_runtime_waker(wake_tx);
    }

    pub fn poll_local_restore(&mut self) -> bool {
        let (chat_restored, routes_restored) = {
            let Some(state) = self.map_state.try_read() else {
                return false;
            };
            let Some(mut chat) = state.chat.try_write() else {
                return false;
            };
            let Some(mut routes) = state.routes.try_write() else {
                return false;
            };
            (
                self.chat_history.poll_restore(&mut chat),
                state.route_history.poll_restore(&mut routes),
            )
        };
        let mut changed = chat_restored || routes_restored;
        let Some(own_uid) = self
            .profile
            .try_read()
            .map(|profile| profile.identity.uid.clone())
        else {
            return changed;
        };
        let Some(objects) = self.local_map_store.take_restored_objects() else {
            return changed;
        };
        let feature_count = objects
            .iter()
            .filter(|info| matches!(&info.payload, MapObjectPayload::Feature(_)))
            .count();
        let tak_count = objects
            .iter()
            .filter(|info| info.sender_uid.starts_with("tak:"))
            .count();
        log::info!(
            "Local map cache restore queued objects={} features={} tak_objects={}",
            objects.len(),
            feature_count,
            tak_count
        );
        self.local_restore =
            prepare_local_restore(objects, &self.local_map_store, own_uid.as_str());
        self.local_restore_total = self.local_restore.len();
        self.local_restore_watermarks = self
            .local_restore
            .iter()
            .filter_map(|info| {
                let MapObjectPayload::Pli(pli) = &info.payload else {
                    return None;
                };
                Some(
                    info.groups
                        .iter()
                        .copied()
                        .map(|group_id| (group_id, pli.uid.clone(), pli.ts))
                        .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect();
        changed |= !self.local_restore.is_empty();
        changed
    }

    pub fn local_restore_remaining(&self) -> usize {
        self.local_restore.len()
    }

    pub fn local_restore_total(&self) -> usize {
        self.local_restore_total
    }

    pub fn local_persistence_snapshot(&self) -> LocalPersistenceSnapshot {
        self.local_map_store.persistence_snapshot()
    }

    pub(crate) fn local_checkpoint_store(&self) -> LocalMapCheckpointStore {
        self.local_map_store.checkpoint_store()
    }

    pub(crate) fn persist_replay_checkpoints(&self, checkpoints: Vec<(String, Vec<u8>)>) {
        let store = self.local_map_store.checkpoint_store();
        for (server_id, replay_cache) in checkpoints {
            store.save(server_id, replay_cache);
        }
    }

    pub fn restore_local_page(
        &mut self,
        map: &mut Map,
        limit: usize,
        max_duration: web_time::Duration,
    ) -> Result<ControllerResult, MapError> {
        let mut restored = 0;
        let started = web_time::Instant::now();
        for _ in 0..limit {
            let Some(info) = self.local_restore.pop_front() else {
                break;
            };
            let kind = match &info.payload {
                MapObjectPayload::Feature(feature) => feature_kind(feature),
                MapObjectPayload::Pli(_) => "pli",
                MapObjectPayload::SelfMarker(_) => "self-marker",
            };
            let object_id = info.object_id.clone();
            let object_started = web_time::Instant::now();
            if let Err(error) = self.restore_local_object(map, info) {
                log::error!(
                    "Unable to restore cached map object kind={} object={}: {error}",
                    kind,
                    short_id(&object_id)
                );
                continue;
            }
            let object_work = object_started.elapsed();
            if object_work >= web_time::Duration::from_millis(50) {
                log::warn!(
                    "Slow local map restore kind={} object={} work_ms={}",
                    kind,
                    short_id(&object_id),
                    object_work.as_millis()
                );
            }
            restored += 1;
            if started.elapsed() >= max_duration {
                break;
            }
        }
        Ok(ControllerResult {
            map_changed: restored > 0,
            ui_changed: restored > 0,
        })
    }

    pub(crate) fn take_local_restore_events(&mut self) -> Vec<RestoredMapObject> {
        std::mem::take(&mut self.local_restore_events)
    }

    pub(crate) fn take_local_restore_watermarks(&mut self) -> Vec<(GroupId, String, u64)> {
        std::mem::take(&mut self.local_restore_watermarks)
    }

    fn restore_local_object(&mut self, map: &mut Map, info: MapObjectInfo) -> Result<(), MapError> {
        let kind = match &info.payload {
            MapObjectPayload::Feature(feature) => feature_kind(feature),
            MapObjectPayload::Pli(_) => "pli",
            MapObjectPayload::SelfMarker(_) => "self-marker",
        };
        let groups = {
            let profile = self.profile.read();
            info.groups
                .iter()
                .filter_map(|id| profile.groups.name_for_id(*id))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let restore_event = RestoredMapObject {
            object_id: info.object_id.clone(),
            kind: kind.to_owned(),
            sender_uid: info.sender_uid.clone(),
            groups: info.groups.clone(),
            encoded_size: info.encoded_size,
            updated_at: info.updated_at,
            received_at: info.received_at,
            position: info.position(),
            callsign: match &info.payload {
                MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => {
                    Some(pli.callsign.clone())
                }
                MapObjectPayload::Feature(_) => None,
            },
        };
        match &info.payload {
            MapObjectPayload::Feature(feature) => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::AddFeature {
                        feature: feature.clone(),
                        source: FeatureSource::Remote,
                    },
                )?;
            }
            MapObjectPayload::Pli(pli) => {
                let now = now_ts().seconds.max(0) as u64;
                if PliFreshness::at(pli.ts, now) == PliFreshness::Expired {
                    self.local_map_store.remove(&info.object_id);
                    return Ok(());
                }
                let Some(position) = pli.pos.as_ref() else {
                    self.local_map_store.remove(&info.object_id);
                    return Ok(());
                };
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::PliLocation(PliLocationUpdate {
                        uid: pli.uid.clone(),
                        callsign: pli.callsign.clone(),
                        lat: position.lat,
                        lon: position.lon,
                        ts: pli.ts,
                        received_at: info.last_report_at(),
                        accuracy: pli.accuracy_m,
                        speed_mps: pli.speed_mps,
                        course_degrees: pli.course_degrees,
                        provider: (!pli.provider.is_empty()).then(|| pli.provider.clone()),
                        elapsed_realtime_ns: (pli.elapsed_realtime_ns > 0)
                            .then_some(pli.elapsed_realtime_ns),
                        symbol: Some(map::pli::PliSymbolAppearance::from_wire(
                            pli.symbol_style,
                            pli.symbol_sidc.clone(),
                            pli.symbol_icon.clone(),
                        )),
                    }),
                )?;
            }
            MapObjectPayload::SelfMarker(_) => return Ok(()),
        }
        log::debug!(
            "Map object restored source=local-storage kind={} object={} sender={} groups=[{}]",
            kind,
            short_id(&info.object_id),
            short_id(&info.sender_uid),
            groups
        );
        let uid = info.object_id.clone();
        self.selection.object_info.write().upsert(info);
        self.sync_received_route(&uid);
        self.local_restore_events.push(restore_event);
        Ok(())
    }

    pub(super) fn mirror_object(
        &mut self,
        map: &mut Map,
        info: MapObjectInfo,
    ) -> Result<ControllerResult, MapError> {
        if let MapObjectPayload::Pli(pli) = &info.payload {
            let own_uid = self.profile.read().identity.uid.clone();
            if pli.uid == format!("tak:{own_uid}") {
                log::trace!("Ignoring TAK PLI echo for local uid={own_uid}");
                return Ok(ControllerResult::unchanged());
            }
        }
        let uid = info.object_id.clone();
        let stale_transient = {
            let state = self.map_state.read();
            let objects = state.object_info.read();
            objects.get(&uid).is_some_and(|existing| {
                matches!(
                    (&existing.payload, &info.payload),
                    (
                        MapObjectPayload::Pli(_) | MapObjectPayload::SelfMarker(_),
                        MapObjectPayload::Pli(_) | MapObjectPayload::SelfMarker(_)
                    )
                ) && existing.updated_at > info.updated_at
            })
        };
        if stale_transient {
            return Ok(ControllerResult::unchanged());
        }
        let render = match &info.payload {
            MapObjectPayload::Feature(feature) => self.renderer.write().render(
                map,
                &self.map_state,
                RenderEvent::AddFeature {
                    feature: feature.clone(),
                    source: FeatureSource::Remote,
                },
            )?,
            MapObjectPayload::Pli(pli) => {
                let Some(position) = pli.pos.as_ref() else {
                    return Ok(ControllerResult::unchanged());
                };
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::PliLocation(PliLocationUpdate {
                        uid: uid.clone(),
                        callsign: pli.callsign.clone(),
                        lat: position.lat,
                        lon: position.lon,
                        ts: pli.ts,
                        received_at: info.last_report_at(),
                        accuracy: pli.accuracy_m,
                        speed_mps: pli.speed_mps,
                        course_degrees: pli.course_degrees,
                        provider: (!pli.provider.is_empty()).then(|| pli.provider.clone()),
                        elapsed_realtime_ns: (pli.elapsed_realtime_ns > 0)
                            .then_some(pli.elapsed_realtime_ns),
                        symbol: Some(map::pli::PliSymbolAppearance::from_wire(
                            pli.symbol_style,
                            pli.symbol_sidc.clone(),
                            pli.symbol_icon.clone(),
                        )),
                    }),
                )?
            }
            MapObjectPayload::SelfMarker(pli) => {
                let Some(position) = pli.pos.as_ref() else {
                    return Ok(ControllerResult::unchanged());
                };
                let stale_pli = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::RemovePli { uid: uid.clone() },
                )?;
                let origin = self
                    .map_state
                    .read()
                    .current_gps
                    .read()
                    .as_ref()
                    .map(|gps| gps.origin)
                    .unwrap_or_default();
                let gps = GpsLocation {
                    latitude: position.lat,
                    longitude: position.lon,
                    timestamp: pli.ts,
                    origin,
                    heading_deg: pli.course_degrees,
                    ..GpsLocation::default()
                };
                *self.map_state.read().current_gps.write() = Some(gps.clone());
                let self_marker = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SelfLocation(gps),
                )?;
                map::renderer::RenderResult {
                    map_changed: stale_pli.map_changed || self_marker.map_changed,
                }
            }
        };
        self.discard_pending_local(&uid);
        self.selection.object_info.write().upsert(info);
        self.persist_object(&uid);
        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: true,
        })
    }

    pub(super) fn remove_mirrored_object(
        &mut self,
        map: &mut Map,
        uid: String,
    ) -> Result<ControllerResult, MapError> {
        let payload = self
            .selection
            .object_info
            .read()
            .get(&uid)
            .map(|info| info.payload.clone());
        let render = match payload {
            Some(MapObjectPayload::Feature(_)) => self.renderer.write().render(
                map,
                &self.map_state,
                RenderEvent::RemoveFeature { uid: uid.clone() },
            )?,
            Some(MapObjectPayload::Pli(_)) | Some(MapObjectPayload::SelfMarker(_)) | None => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::RemovePli { uid: uid.clone() },
                )?
            }
        };
        self.discard_pending_local(&uid);
        self.selection.object_info.write().remove(&uid);
        self.remove_persisted_object(&uid);
        Ok(ControllerResult {
            map_changed: render.map_changed,
            ui_changed: true,
        })
    }

    pub(super) fn persist_object(&self, uid: &str) {
        if let Some(info) = self.selection.object_info.read().get(uid).cloned() {
            self.persist_info(&info);
        }
    }

    pub(super) fn persist_info(&self, info: &MapObjectInfo) {
        if matches!(&info.payload, MapObjectPayload::SelfMarker(_))
            || (info.owner_plugin_id.is_some() && !info.plugin_persistent)
        {
            self.local_map_store.remove(&info.object_id);
        } else if self.tak_objects_persistent || !info.sender_uid.starts_with("tak:") {
            self.local_map_store.upsert(info.clone());
        }
    }

    pub(super) fn remove_persisted_object(&self, uid: &str) {
        self.local_map_store.remove(uid);
    }

    pub(super) fn discard_pending_local(&mut self, uid: &str) {
        self.local_restore.retain(|info| info.object_id != uid);
    }
}

#[cfg(all(test, feature = "milgraphics"))]
mod tests {
    use crate::felrax_message::{
        Feature, MarkerRoute, MilGraphic, MilSymbol, Point, Rgba, Style, feature::Geom,
    };
    use crate::map::MapObjectPayload;
    use crate::map::controller::InteractionInput;
    use crate::map::{MapController, MapObjectInfo};
    use crate::network::{bus::NetworkBus, protocol_worker::GroupMessageWorker};
    use crate::profile::load_profile_store;
    use galileo::MapBuilder;
    use std::sync::Arc;

    fn object(uid: &str, geom: Geom) -> MapObjectInfo {
        let feature = Feature {
            uid: uid.into(),
            style: Some(Style {
                rgba: Some(Rgba {
                    r: 1,
                    g: 2,
                    b: 3,
                    a: 255,
                }),
                ..Default::default()
            }),
            pos: Some(Point {
                lat: 58.0,
                lon: 25.0,
            }),
            geom: Some(geom),
        };
        MapObjectInfo::feature(feature, 1, "sender".into(), vec![7], false, 0)
    }

    fn drone(uid: &str) -> MapObjectInfo {
        object(
            uid,
            Geom::Milsymbol(MilSymbol {
                sidc: "140301000011030000000000000000".into(),
                ..Default::default()
            }),
        )
    }

    fn waypoint(marker: Option<&str>) -> MapObjectInfo {
        object(
            "waypoint",
            Geom::Milgraphic(MilGraphic {
                drawing_resolution: 0.0,
                width: 0.0,
                sidc: "FELRAX:SURVEY".into(),
                control_points: vec![Point {
                    lat: 58.0,
                    lon: 25.0,
                }],
                route: marker.map(|marker| MarkerRoute {
                    marker_uid: marker.into(),
                    speed_kmh: 40,
                }),
            }),
        )
    }

    #[test]
    fn received_routes_are_restored_moved_and_cleared() {
        let directory =
            std::env::temp_dir().join(format!("felrax-route-test-{}", uuid::Uuid::new_v4()));
        let store = load_profile_store(&directory);
        let worker = GroupMessageWorker::start(store.clone(), Arc::new(NetworkBus::new())).unwrap();
        let mut controller = MapController::new(store, worker.handle());
        let mut map = MapBuilder::default().build();
        controller.initialize(&mut map).unwrap();
        for info in [drone("a"), waypoint(Some("a")), drone("b")] {
            controller.restore_local_object(&mut map, info).unwrap();
        }
        let linked =
            |controller: &MapController| controller.renderer.read().markers_routed_to("waypoint");
        assert_eq!(linked(&controller), ["a"]);
        for (marker, expected) in [(Some("b"), vec!["b"]), (None, vec![])] {
            controller
                .selection
                .object_info
                .write()
                .upsert(waypoint(marker));
            controller.sync_received_route("waypoint");
            assert_eq!(linked(&controller), expected);
        }
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_preview_never_brings_back_a_removed_or_hidden_object() {
        let directory =
            std::env::temp_dir().join(format!("felrax-preview-test-{}", uuid::Uuid::new_v4()));
        let store = load_profile_store(&directory);
        let worker = GroupMessageWorker::start(store.clone(), Arc::new(NetworkBus::new())).unwrap();
        let mut controller = MapController::new(store, worker.handle());
        let mut map = MapBuilder::default().build();
        controller.initialize(&mut map).unwrap();
        let info = waypoint(None);
        let MapObjectPayload::Feature(feature) = info.payload.clone() else {
            panic!();
        };
        let mut preview = |controller: &mut MapController| {
            controller
                .handle_interaction(
                    &mut map,
                    InteractionInput::PreviewFeature {
                        feature: Box::new(feature.clone()),
                    },
                )
                .unwrap()
                .map_changed
        };
        assert!(!preview(&mut controller));
        controller.selection.object_info.write().upsert(info);
        assert!(preview(&mut controller));
        let hidden = controller.map_state.read().hidden_feature_uids.clone();
        hidden.write().insert("waypoint".into());
        assert!(!preview(&mut controller));
        let _ = std::fs::remove_dir_all(directory);
    }
}
