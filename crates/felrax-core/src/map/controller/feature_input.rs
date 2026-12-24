//! Map feature input handling for map controller.

use super::{
    ControllerResult, EnvelopeBuilder, Feature, FeatureInput, FeatureReceiver, GroupId, Map,
    MapController, MapError, MapObjectInfo, MapObjectPayload, PublishObserver, PublishUpdateKind,
    RenderEvent, feature_kind, now_ts, short_id,
};
use crate::map::TakDeliveryDestination;
use crate::map::renderer::RenderReceiver as _;
use crate::tak::{self, TAK_BROADCAST_GROUP};
use crate::text::{self, normalize_feature_text};

impl MapController {
    fn add_feature(
        &mut self,
        map: &mut Map,
        mut feature: Feature,
        plugin_owner: Option<(String, bool)>,
    ) -> Result<ControllerResult, MapError> {
        normalize_feature_text(&mut feature);
        let is_pending_share = plugin_owner.is_none();
        let identity = {
            let profile = self.profile.read();
            profile.identity.clone()
        };
        let mut info = MapObjectInfo::feature(
            feature.clone(),
            now_ts().seconds.max(0) as u64,
            identity.uid.clone(),
            Vec::new(),
            true,
            0,
        );
        if let Some((owner_plugin_id, persistent)) = plugin_owner {
            info.owner_plugin_id = Some(owner_plugin_id);
            info.plugin_persistent = persistent;
        }
        let pending_share = is_pending_share.then(|| feature.clone());
        let kind = feature_kind(&feature);
        let feature_uid = feature.uid.clone();
        match self.receive_feature(map, feature, true) {
            Ok(result) => {
                self.map_state.read().object_info.write().upsert(info);
                self.persist_object(&feature_uid);
                log::trace!(
                    "Map object created source=local kind={} object={} sharing={}",
                    kind,
                    short_id(&feature_uid),
                    if is_pending_share { "pending" } else { "local" }
                );
                if let Some(feature) = pending_share {
                    self.map_state
                        .read()
                        .pending_feature_shares
                        .write()
                        .push_back(feature);
                }
                Ok(result)
            }
            Err(err) => {
                log::error!("Failed to add feature: {}", err);
                Err(err)
            }
        }
    }

    fn add_feature_shared(
        &mut self,
        map: &mut Map,
        mut feature: Feature,
        groups: Vec<GroupId>,
    ) -> Result<ControllerResult, MapError> {
        normalize_feature_text(&mut feature);
        let (identity, valid_groups) = {
            let profile = self.profile.read();
            let groups = groups
                .into_iter()
                .filter(|group| profile.groups.send_group(*group).is_some())
                .collect::<Vec<_>>();
            (profile.identity.clone(), groups)
        };
        let envelope_size = self.broadcast_feature_added_to(feature.clone(), &valid_groups);
        let info = MapObjectInfo::feature(
            feature.clone(),
            now_ts().seconds.max(0) as u64,
            identity.uid.clone(),
            valid_groups.clone(),
            true,
            envelope_size,
        );
        let feature_uid = feature.uid.clone();
        let group_names = {
            let profile = self.profile.read();
            valid_groups
                .iter()
                .filter_map(|id| profile.groups.name_for_id(*id))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match self.receive_feature(map, feature, true) {
            Ok(result) => {
                self.map_state.read().object_info.write().upsert(info);
                self.persist_object(&feature_uid);
                log::trace!(
                    "Map object created source=local object={} groups=[{}] sharing={}",
                    short_id(&feature_uid),
                    group_names,
                    if valid_groups.is_empty() {
                        "local"
                    } else {
                        "sent"
                    }
                );
                Ok(result)
            }
            Err(err) => {
                log::error!("Failed to add shared feature: {}", err);
                Err(err)
            }
        }
    }

    fn share_feature(
        &mut self,
        uid: &str,
        groups: Vec<GroupId>,
        publication: Option<PublishObserver>,
    ) -> Result<ControllerResult, MapError> {
        let feature =
            self.map_state
                .read()
                .object_info
                .read()
                .get(uid)
                .and_then(|info| match &info.payload {
                    MapObjectPayload::Feature(feature) => Some(feature.clone()),
                    _ => None,
                });
        let Some(feature) = feature else {
            if let Some(publication) = publication.as_ref() {
                for group in groups {
                    publication.update(
                        group,
                        PublishUpdateKind::Failed {
                            reason: "map object no longer exists".to_owned(),
                        },
                    );
                }
            }
            return Ok(ControllerResult::unchanged());
        };
        let (valid_groups, invalid_groups) = {
            let profile = self.profile.read();
            groups
                .into_iter()
                .partition::<Vec<_>, _>(|group| profile.groups.send_group(*group).is_some())
        };
        if let Some(publication) = publication.as_ref() {
            for group in invalid_groups {
                publication.update(
                    group,
                    PublishUpdateKind::Failed {
                        reason: "Group is no longer enabled for sending".to_owned(),
                    },
                );
            }
        }
        if valid_groups.is_empty() {
            return Ok(ControllerResult::unchanged());
        }
        let envelope_size = if let Some(publication) = publication.as_ref() {
            self.publish_feature_added_to(feature, &valid_groups, publication)
        } else {
            self.broadcast_feature_added_to(feature, &valid_groups)
        };
        let group_names = {
            let profile = self.profile.read();
            valid_groups
                .iter()
                .filter_map(|id| profile.groups.name_for_id(*id))
                .collect::<Vec<_>>()
                .join(", ")
        };
        self.map_state
            .read()
            .object_info
            .write()
            .add_groups(uid, &valid_groups, envelope_size);
        self.persist_object(uid);
        log::trace!(
            "Map object shared source=local object={} groups=[{}] bytes={}",
            short_id(uid),
            group_names,
            envelope_size
        );
        Ok(ControllerResult {
            map_changed: false,
            ui_changed: true,
        })
    }

    fn send_feature_to_tak_destinations(
        &mut self,
        uid: &str,
        destinations: Vec<TakDeliveryDestination>,
        geochat: Vec<(String, Vec<String>)>,
    ) -> ControllerResult {
        let feature =
            self.map_state
                .read()
                .object_info
                .read()
                .get(uid)
                .and_then(|info| match &info.payload {
                    MapObjectPayload::Feature(feature) => Some(feature.clone()),
                    _ => None,
                });
        let Some(feature) = feature else {
            log::warn!("TAK send ignored because map object is missing object={uid}");
            return ControllerResult::unchanged();
        };
        let enabled_servers = {
            let profile = self.profile.read();
            profile
                .settings
                .tak_servers
                .iter()
                .filter(|server| server.enabled && server.send_to_tak)
                .map(|server| server.id.clone())
                .collect::<std::collections::HashSet<_>>()
        };
        // GeoChat is a one-time directed share. Never persist it as a
        // server channel or automatically forward later edits to the server.
        let mut result = ControllerResult::unchanged();
        if !geochat.is_empty() {
            let identity = self.profile.read().identity.clone();
            for (room_id, recipients) in geochat {
                let Some((server, _)) = tak::parse_tak_server_group_chat_id(&room_id) else {
                    continue;
                };
                if !enabled_servers.contains(server) || {
                    let state = self.map_state.read();
                    let chat = state.chat.read();
                    chat.tak_room_removed(&room_id) || chat.tak_room_hidden(&room_id)
                } {
                    continue;
                }
                let directed = tak::encode_feature_with_sender(
                    &feature,
                    now_ts().seconds.max(0) as u64,
                    &identity.uid,
                    &identity.callsign,
                )
                .and_then(|cot| tak::address_geochat_cot(&cot, &recipients));
                if !self.send_tak_to_servers(directed, &[server.to_owned()]) {
                    log::warn!("Unable to queue directed GeoChat share");
                    continue;
                }
                result.ui_changed |= self
                    .map_state
                    .read()
                    .object_info
                    .write()
                    .record_geochat_share(uid, room_id);
            }
            if result.ui_changed {
                self.persist_object(uid);
            }
            if destinations.is_empty() {
                return result;
            }
        }
        let requested_destinations = destinations.len();
        let mut destinations = destinations
            .into_iter()
            .filter(|destination| enabled_servers.contains(&destination.server_id))
            .collect::<Vec<_>>();
        destinations.sort_by(|left, right| {
            left.server_id
                .cmp(&right.server_id)
                .then_with(|| left.group_name.cmp(&right.group_name))
        });
        destinations.dedup();
        if destinations.is_empty() {
            log::warn!(
                "TAK send ignored because no selected destinations are enabled object={uid} requested={}",
                requested_destinations
            );
            return result;
        }
        if !self.send_tak_feature_to_destinations(&feature, &destinations) {
            log::error!(
                "TAK send could not be queued object={uid} destinations={}",
                destinations.len()
            );
            return result;
        }
        log::info!(
            "TAK feature queued object={uid} destinations={}",
            destinations.len()
        );
        self.map_state
            .read()
            .object_info
            .write()
            .add_tak_destinations(uid, &destinations);
        self.persist_object(uid);
        ControllerResult {
            map_changed: false,
            ui_changed: true,
        }
    }

    fn update_feature(
        &mut self,
        map: &mut Map,
        mut feature: Feature,
    ) -> Result<ControllerResult, MapError> {
        text::normalize_feature_text(&mut feature);
        let (groups, tak_server_ids, tak_destinations) = self
            .map_state
            .read()
            .object_info
            .read()
            .get(&feature.uid)
            .map(|info| {
                (
                    info.groups.clone(),
                    info.tak_server_ids.clone(),
                    info.tak_destinations.clone(),
                )
            })
            .unwrap_or_default();
        if !tak_destinations.is_empty() {
            self.send_tak_feature_to_destinations(&feature, &tak_destinations);
        } else if !tak_server_ids.is_empty() {
            self.send_tak_feature_to_servers(&feature, &tak_server_ids);
        }
        let identity = self.profile.read().identity.clone();
        let envelope_size = self.broadcast_to(&groups, |identity, group, sequence| {
            EnvelopeBuilder::update_feature_command(identity, group, sequence, feature.clone())
        });
        let info = MapObjectInfo::feature(
            feature.clone(),
            now_ts().seconds.max(0) as u64,
            identity.uid.clone(),
            groups,
            true,
            envelope_size,
        );
        let uid = feature.uid.clone();
        let result = self.receive_feature(map, feature, true)?;
        self.map_state.read().object_info.write().upsert(info);
        self.persist_object(&uid);
        Ok(result)
    }

    fn delete_object(&mut self, map: &mut Map, uid: String) -> Result<ControllerResult, MapError> {
        self.discard_pending_local(&uid);
        let info = self.map_state.read().object_info.read().get(&uid).cloned();
        let own_uid = self.profile.read().identity.uid.clone();

        let result = match info.as_ref().map(|info| &info.payload) {
            Some(MapObjectPayload::SelfMarker(_)) => {
                log::warn!("Ignoring attempt to delete the self PLI uid={uid}");
                return Ok(ControllerResult::unchanged());
            }
            Some(MapObjectPayload::Pli(_)) => {
                self.map_state
                    .read()
                    .hidden_feature_uids
                    .write()
                    .remove(&uid);
                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::RemovePli { uid: uid.clone() },
                )?;
                ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: true,
                }
            }
            Some(MapObjectPayload::Feature(_)) => {
                let owned = info.as_ref().is_some_and(|info| info.sender_uid == own_uid);
                if owned {
                    let groups = info
                        .as_ref()
                        .map(|info| info.groups.as_slice())
                        .unwrap_or_default();
                    if let Some(info) = info.as_ref() {
                        if !info.tak_destinations.is_empty() {
                            for destination in &info.tak_destinations {
                                let cot = tak::encode_remove(&uid);
                                if let Some(group_name) = destination.group_name.as_deref() {
                                    self.send_tak_to_server_group(
                                        cot,
                                        &destination.server_id,
                                        group_name,
                                    );
                                } else {
                                    self.send_tak_to_server_group(
                                        cot,
                                        &destination.server_id,
                                        TAK_BROADCAST_GROUP,
                                    );
                                }
                            }
                        } else if !info.tak_server_ids.is_empty() {
                            self.send_tak_to_servers(
                                Some(tak::encode_remove(&uid)),
                                &info.tak_server_ids,
                            );
                        }
                    }
                    self.defer_feature_removed_to(uid.clone(), groups);
                } else {
                    self.map_state
                        .read()
                        .hidden_feature_uids
                        .write()
                        .insert(uid.clone());
                }
                self.remove_feature(map, uid.clone(), true)?
            }
            None => {
                let feature = self.remove_feature(map, uid.clone(), true)?;
                let pli = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::RemovePli { uid: uid.clone() },
                )?;
                ControllerResult {
                    map_changed: feature.map_changed || pli.map_changed,
                    ui_changed: feature.ui_changed || pli.map_changed,
                }
            }
        };

        let state = self.map_state.read();
        state.object_info.write().remove(&uid);
        state
            .selected_features
            .write()
            .retain(|selected| selected != &uid);
        if state.selected_features.read().is_empty() {
            *state.selection_screen_position.write() = None;
            *state.pending_selection_position.write() = None;
        }
        drop(state);
        self.remove_persisted_object(&uid);

        Ok(result)
    }

    pub(super) fn handle_feature(
        &mut self,
        map: &mut Map,
        event: FeatureInput,
    ) -> Result<ControllerResult, MapError> {
        if let FeatureInput::Add { feature }
        | FeatureInput::AddAndPublish { feature, .. }
        | FeatureInput::AddPlugin { feature, .. }
        | FeatureInput::Update { feature } = &event
            && let Some(crate::felrax_message::feature::Geom::Text(label)) = &feature.geom
            && !text::has_map_text(&label.value)
        {
            return Ok(ControllerResult::unchanged());
        }
        if !matches!(
            event,
            FeatureInput::MirrorUpsert { .. } | FeatureInput::MirrorRemove { .. }
        ) && let Some(forwarder) = self.feature_forwarder.as_ref()
        {
            let _ = forwarder.send(event);
            return Ok(ControllerResult::unchanged());
        }
        match event {
            FeatureInput::Add { feature } => self.add_feature(map, feature, None),
            FeatureInput::AddAndPublish { feature, groups } => {
                self.add_feature_shared(map, feature, groups)
            }
            FeatureInput::AddPlugin {
                feature,
                owner_plugin_id,
                persistent,
            } => self.add_feature(map, feature, Some((owner_plugin_id, persistent))),
            FeatureInput::Update { feature } => self.update_feature(map, feature),
            FeatureInput::Share {
                uid,
                groups,
                publication,
            } => self.share_feature(&uid, groups, publication),
            FeatureInput::SendToTak {
                uid,
                destinations,
                geochat,
            } => Ok(self.send_feature_to_tak_destinations(&uid, destinations, geochat)),
            FeatureInput::Remove { uid } => self.delete_object(map, uid),
            FeatureInput::MirrorUpsert { info } => self.mirror_object(map, *info),
            FeatureInput::MirrorRemove { uid } => self.remove_mirrored_object(map, uid),
        }
    }
}
