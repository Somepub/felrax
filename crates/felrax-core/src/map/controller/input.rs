#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::camera::desktop::{start_capture, stop_capture};
#[cfg(target_os = "android")]
use crate::{
    camera::android::{configure_camera, set_stream_groups, start_capture, stop_capture},
    felrax_message::StreamTransport,
};
use crate::{
    diagnostics::{feature_kind, short_id},
    envelope::{self, EnvelopeBuilder},
    felrax_message::Feature,
    group::GroupId,
    map::{
        MapClickContext, MapError, MapFocusViewport, MapObjectInfo, MapObjectPayload,
        chat::ChatMessage,
        controller::{
            ControllerResult, FeatureReceiver as _, MapController, camera::CameraInput,
            chat::ChatInput,
        },
        focus_map_object, map_focus_screen_center,
        renderer::{RenderEvent, RenderReceiver as _},
    },
    network::bus::{PublishObserver, PublishUpdateKind},
    plugin::PluginCommand,
    text::{self, normalize_feature_text},
    time::now_ts,
};
use galileo::Map;
use galileo_types::cartesian::Point2;

#[derive(Debug, Clone)]
pub enum InputEvent {
    Feature(FeatureInput),
    Chat(ChatInput),
    Interaction(InteractionInput),
    Camera(CameraInput),
    Maintenance(MaintenanceInput),
}

#[derive(Debug, Clone)]
pub enum FeatureInput {
    Add {
        feature: Feature,
    },
    AddAndPublish {
        feature: Feature,
        groups: Vec<GroupId>,
    },
    AddPlugin {
        feature: Feature,
        owner_plugin_id: String,
        persistent: bool,
    },
    Update {
        feature: Feature,
    },
    Share {
        uid: String,
        groups: Vec<GroupId>,
        publication: Option<PublishObserver>,
    },
    Remove {
        uid: String,
    },
    MirrorUpsert {
        info: MapObjectInfo,
    },
    MirrorRemove {
        uid: String,
    },
}

#[derive(Debug, Clone, Copy)]
pub enum MaintenanceInput {
    ClearLocalMapObjects,
    RefreshDisplayScale,
}

#[derive(Debug, Clone)]
pub enum InteractionInput {
    Select {
        uids: Vec<String>,
        screen_position: Point2,
        coordinates: Option<(f64, f64)>,
    },
    OpenAddMenu {
        context: MapClickContext,
    },
    ClearSelection,
    ClearSelectionFromMap {
        context: Option<MapClickContext>,
    },
    SetDraftPoints {
        points: Vec<Point2>,
        graphic_sidc: Option<String>,
        graphic_label: Option<String>,
        graphic_stroke: Option<String>,
        graphic_fill: Option<String>,
        graphic_stroke_width: Option<f32>,
    },
    ClearDraftPoints,
}

pub trait InputReceiver {
    fn receive_input(
        &mut self,
        map: &mut Map,
        event: InputEvent,
    ) -> Result<ControllerResult, MapError>;
}

impl InputReceiver for MapController {
    fn receive_input(
        &mut self,
        map: &mut Map,
        event: InputEvent,
    ) -> Result<ControllerResult, MapError> {
        match event {
            InputEvent::Feature(feature) => self.handle_feature(map, feature),
            InputEvent::Interaction(interaction) => self.handle_interaction(map, interaction),
            InputEvent::Chat(chat) => self.handle_chat(map, chat),
            InputEvent::Camera(camera) => self.handle_camera_input(map, camera),
            InputEvent::Maintenance(maintenance) => self.handle_maintenance(map, maintenance),
        }
    }
}

impl MapController {
    fn handle_maintenance(
        &mut self,
        map: &mut Map,
        event: MaintenanceInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            MaintenanceInput::ClearLocalMapObjects => {
                let objects = self.local_map_store.objects();
                self.local_restore.clear();
                let removed = self.local_map_store.clear();
                let mut result = ControllerResult {
                    map_changed: false,
                    ui_changed: removed > 0,
                };
                for info in objects {
                    let current = match info.payload {
                        MapObjectPayload::Feature(_) => {
                            self.remove_feature(map, info.object_id.clone(), true)?
                        }
                        MapObjectPayload::Pli(_) => {
                            let render = self.renderer.write().render(
                                map,
                                &self.map_state,
                                RenderEvent::RemovePli {
                                    uid: info.object_id.clone(),
                                },
                            )?;
                            ControllerResult {
                                map_changed: render.map_changed,
                                ui_changed: true,
                            }
                        }
                        MapObjectPayload::SelfMarker(_) => ControllerResult::unchanged(),
                    };
                    result.merge(current);
                    self.map_state
                        .read()
                        .object_info
                        .write()
                        .remove(&info.object_id);
                }
                let state = self.map_state.read();
                state.selected_features.write().clear();
                *state.selection_screen_position.write() = None;
                *state.selection_coordinates.write() = None;
                log::info!("Cleared {removed} locally stored map objects");
                Ok(result)
            }
            MaintenanceInput::RefreshDisplayScale => {
                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::RefreshDisplayScale,
                )?;
                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: render.map_changed,
                })
            }
        }
    }

    fn add_feature(
        &mut self,
        map: &mut Map,
        mut feature: Feature,
        plugin_owner: Option<(String, bool)>,
    ) -> Result<ControllerResult, MapError> {
        normalize_feature_text(&mut feature);
        let (mut auto_groups, identity) = {
            let profile = self.profile.read();
            (
                profile
                    .groups
                    .auto_send_group()
                    .map(|group| vec![group.id])
                    .unwrap_or_default(),
                profile.identity.clone(),
            )
        };
        if plugin_owner.is_some() {
            auto_groups.clear();
        }

        let envelope_size = self.broadcast_feature_added_to(feature.clone(), &auto_groups);
        let mut info = MapObjectInfo::feature(
            feature.clone(),
            now_ts().seconds.max(0) as u64,
            identity.uid.clone(),
            auto_groups.clone(),
            true,
            envelope_size,
        );
        if let Some((owner_plugin_id, persistent)) = plugin_owner {
            info.owner_plugin_id = Some(owner_plugin_id);
            info.plugin_persistent = persistent;
        }
        let pending_share = auto_groups.is_empty().then(|| feature.clone());
        let kind = feature_kind(&feature);
        let feature_uid = feature.uid.clone();
        let group_names = {
            let profile = self.profile.read();
            auto_groups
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
                    "Map object created source=local kind={} object={} groups=[{}] sharing={}",
                    kind,
                    short_id(&feature_uid),
                    group_names,
                    if auto_groups.is_empty() {
                        "pending"
                    } else {
                        "sent"
                    }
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
                    "Map object created by stress source=local object={} groups=[{}] sharing={}",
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

    fn update_feature(
        &mut self,
        map: &mut Map,
        mut feature: Feature,
    ) -> Result<ControllerResult, MapError> {
        text::normalize_feature_text(&mut feature);
        let groups = self
            .map_state
            .read()
            .object_info
            .read()
            .get(&feature.uid)
            .map(|info| info.groups.clone())
            .unwrap_or_default();
        let prior_feature = self
            .map_state
            .read()
            .object_info
            .read()
            .get(&feature.uid)
            .and_then(|info| match &info.payload {
                MapObjectPayload::Feature(feature) => Some(feature.clone()),
                _ => None,
            });
        let position_only = prior_feature.as_ref().is_some_and(|prior| {
            let mut prior_without_position = prior.clone();
            prior_without_position.pos = feature.pos.clone();
            prior_without_position == feature && prior.pos != feature.pos
        });
        let identity = self.profile.read().identity.clone();
        let envelope_size = self.broadcast_to(&groups, |identity, group, sequence| {
            if position_only && let Some(position) = feature.pos.as_ref() {
                EnvelopeBuilder::move_feature_command(
                    identity,
                    group,
                    sequence,
                    feature.uid.clone(),
                    position.lat,
                    position.lon,
                )
            } else {
                EnvelopeBuilder::update_feature_command(identity, group, sequence, feature.clone())
            }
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
        }
        drop(state);
        self.remove_persisted_object(&uid);

        Ok(result)
    }

    fn handle_feature(
        &mut self,
        map: &mut Map,
        event: FeatureInput,
    ) -> Result<ControllerResult, MapError> {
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
            FeatureInput::Remove { uid } => self.delete_object(map, uid),
            FeatureInput::MirrorUpsert { info } => self.mirror_object(map, info),
            FeatureInput::MirrorRemove { uid } => self.remove_mirrored_object(map, uid),
        }
    }

    fn handle_interaction(
        &mut self,
        map: &mut Map,
        event: InteractionInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            InteractionInput::Select {
                uids,
                screen_position,
                coordinates,
            } => {
                log::trace!(
                    "Applying map selection uids={uids:?}, screen_position={screen_position:?}"
                );
                let state = self.map_state.read();
                let focus = if uids.len() == 1 {
                    state.object_info.read().get(&uids[0]).cloned()
                } else {
                    None
                };
                let center = focus.as_ref().and_then(MapObjectInfo::focus_position);
                *state.selected_features.write() = uids;
                let menu_position = if center.is_some() {
                    let size = map.view().size();
                    map_focus_screen_center(size.width(), size.height(), MapFocusViewport::Panel)
                } else {
                    screen_position
                };
                *state.selection_screen_position.write() = Some(menu_position);
                *state.selection_coordinates.write() = coordinates;

                let map_changed = if let Some(info) = focus {
                    focus_map_object(map, &info, Some(16.0), MapFocusViewport::Panel);
                    true
                } else {
                    false
                };

                Ok(ControllerResult {
                    map_changed,
                    ui_changed: true,
                })
            }

            InteractionInput::ClearSelection => {
                log::trace!("Clearing map selection");
                let state = self.map_state.read();
                state.selected_features.write().clear();
                *state.selection_screen_position.write() = None;
                *state.selection_coordinates.write() = None;

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InteractionInput::ClearSelectionFromMap { context } => {
                log::trace!("Clearing map selection after empty map click");
                let state = self.map_state.read();
                if let Some(context) = context {
                    state.mark_empty_map_clicked(context);
                }
                state.selected_features.write().clear();
                *state.selection_screen_position.write() = None;
                *state.selection_coordinates.write() = None;

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InteractionInput::OpenAddMenu { context } => {
                let state = self.map_state.read();
                state.selected_features.write().clear();
                *state.selection_screen_position.write() = None;
                *state.selection_coordinates.write() = None;
                *state.add_menu_request.write() = Some(context);
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InteractionInput::SetDraftPoints {
                points,
                graphic_sidc,
                graphic_label,
                graphic_stroke,
                graphic_fill,
                graphic_stroke_width,
            } => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetDraftPoints {
                        points,
                        draft_graphic_sidc: graphic_sidc,
                        draft_graphic_label: graphic_label,
                        draft_graphic_stroke: graphic_stroke,
                        draft_graphic_fill: graphic_fill,
                        draft_graphic_stroke_width: graphic_stroke_width,
                    },
                )?;

                Ok(ControllerResult {
                    map_changed: true,
                    ui_changed: false,
                })
            }

            InteractionInput::ClearDraftPoints => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::ClearDraftPoints,
                )?;

                Ok(ControllerResult {
                    map_changed: true,
                    ui_changed: false,
                })
            }
        }
    }

    fn handle_chat(
        &mut self,
        map: &mut Map,
        event: ChatInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            ChatInput::Open { uid } => {
                self.map_state.read().chat.write().active_uid = Some(uid.clone());

                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetPliUnread { uid, unread: false },
                )?;

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: true,
                })
            }

            ChatInput::Close => {
                self.map_state.read().chat.write().active_uid = None;

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            ChatInput::SendMessage { to_uid, text } => {
                if self.profile_store.is_hosted_view() {
                    self.profile_store
                        .forward_hosted_command(PluginCommand::SendChatMessage { to_uid, text });
                    return Ok(ControllerResult::unchanged());
                }
                let msg = ChatMessage {
                    uid: envelope::random_object_id(),
                    text: text.clone(),
                    ts: now_ts().seconds as u64,
                    from_self: true,
                };

                self.map_state
                    .read()
                    .chat
                    .write()
                    .push_message(to_uid.clone(), msg.clone());

                self.broadcast_chat_message(to_uid, text, msg.uid);

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            ChatInput::ReceiveMessage { from_uid, message } => {
                let pushed = self
                    .map_state
                    .read()
                    .chat
                    .write()
                    .push_message(from_uid.clone(), message);

                if !pushed {
                    return Ok(ControllerResult::unchanged());
                }

                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetPliUnread {
                        uid: from_uid,
                        unread: true,
                    },
                )?;

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: true,
                })
            }

            ChatInput::MarkRead { uid } => {
                self.map_state.read().chat.write().mark_read(&uid);

                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetPliUnread { uid, unread: false },
                )?;

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: true,
                })
            }
        }
    }

    fn handle_camera_input(
        &mut self,
        _map: &mut Map,
        event: CameraInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            CameraInput::StartStreaming {
                groups,
                transport,
                width,
                height,
                fps,
                bitrate,
                iframe,
                front,
                #[cfg(not(target_os = "android"))]
                camera_device,
            } => {
                let (device_uid, groups) = {
                    let profile = self.profile.read();
                    let groups = groups
                        .into_iter()
                        .filter(|group_id| profile.groups.send_group(*group_id).is_some())
                        .collect::<Vec<_>>();
                    (profile.identity.uid.clone(), groups)
                };
                if groups.is_empty() {
                    log::warn!("Refusing to start camera stream without a TX-capable channel");
                    return Ok(ControllerResult::unchanged());
                }
                self.camera_stream_groups = groups;

                #[cfg(target_arch = "wasm32")]
                let _ = (transport, width, height, fps, camera_device, &device_uid);

                #[cfg(not(target_os = "android"))]
                let _ = (bitrate, iframe, front);

                #[cfg(target_os = "android")]
                {
                    configure_camera(
                        fps as i32,
                        bitrate as i32,
                        width as i32,
                        height as i32,
                        front,
                        iframe as i32,
                    );
                    set_stream_groups(&self.camera_stream_groups);

                    let mode_str = match transport {
                        StreamTransport::RtpUdp => "RTP_UDP",
                        StreamTransport::Webrtc => "IROH",
                    };

                    start_capture(&device_uid, mode_str);

                    self.broadcast_stream_announce_to(
                        &device_uid,
                        transport,
                        true,
                        &self.camera_stream_groups,
                    );
                }

                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    start_capture(camera_device, width, height, fps);

                    self.broadcast_stream_announce_to(
                        &device_uid,
                        transport,
                        true,
                        &self.camera_stream_groups,
                    );
                }

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            CameraInput::StopStreaming { transport } => {
                let device_uid = self.profile.read().identity.uid.clone();
                let groups = std::mem::take(&mut self.camera_stream_groups);

                #[cfg(target_arch = "wasm32")]
                let _ = (transport, &device_uid, &groups);

                #[cfg(target_os = "android")]
                {
                    let mode_str = match transport {
                        StreamTransport::RtpUdp => "RTP_UDP",
                        StreamTransport::Webrtc => "IROH",
                    };

                    stop_capture(mode_str);
                    set_stream_groups(&[]);

                    self.broadcast_stream_announce_to(&device_uid, transport, false, &groups);
                }

                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    stop_capture();

                    self.broadcast_stream_announce_to(&device_uid, transport, false, &groups);
                }

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
        }
    }
}
