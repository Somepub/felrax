use crate::{
    diagnostics::{feature_kind, short_id},
    felrax_message::Feature,
    group::GroupId,
    map::{
        MapError, MapObjectInfo, MapObjectPayload,
        chat::ChatMessage,
        controller::{
            ControllerResult, FeatureReceiver as _, MapController, camera::CameraInput,
            chat::ChatInput,
        },
        renderer::{RenderEvent, RenderReceiver as _},
        web_mercator_to_lat_lon,
    },
    time::now_ts,
};
use galileo::Map;
use galileo_types::{
    cartesian::{CartesianPoint2d as _, Point2},
    geo::{NewGeoPoint as _, impls::GeoPoint2d},
};
use log::error;
use short_uuid::short;
use std::time::Duration;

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
    Add { feature: Feature },
    Share { uid: String, groups: Vec<GroupId> },
    Remove { uid: String },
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
        context: crate::map::MapClickContext,
    },
    ClearSelection,
    ClearSelectionFromMap,
    SetDraftPoints {
        points: Vec<Point2>,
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
        feature: Feature,
    ) -> Result<ControllerResult, MapError> {
        let (auto_groups, identity) = {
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

        let envelope_size = self.broadcast_feature_added_to(feature.clone(), &auto_groups);
        let info = MapObjectInfo::feature(
            feature.clone(),
            now_ts().seconds.max(0) as u64,
            identity.uid.clone(),
            auto_groups.clone(),
            true,
            envelope_size,
        );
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
                log::debug!(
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
                error!("Failed to add feature: {}", err);
                Err(err)
            }
        }
    }

    fn share_feature(
        &mut self,
        uid: &str,
        groups: Vec<GroupId>,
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
            return Ok(ControllerResult::unchanged());
        };
        let valid_groups = {
            let profile = self.profile.read();
            groups
                .into_iter()
                .filter(|group| profile.groups.send_group(*group).is_some())
                .collect::<Vec<_>>()
        };
        if valid_groups.is_empty() {
            return Ok(ControllerResult::unchanged());
        }
        let envelope_size = self.broadcast_feature_added_to(feature, &valid_groups);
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
        log::debug!(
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
                    .hidden_object_uids
                    .write()
                    .insert(uid.clone());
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
                    self.broadcast_feature_removed_to(uid.clone(), groups);
                } else {
                    self.map_state
                        .read()
                        .hidden_object_uids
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
        match event {
            FeatureInput::Add { feature } => self.add_feature(map, feature),
            FeatureInput::Share { uid, groups } => self.share_feature(&uid, groups),
            FeatureInput::Remove { uid } => self.delete_object(map, uid),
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
                log::info!(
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
                    visible_map_center(size.width(), size.height())
                } else {
                    screen_position
                };
                *state.selection_screen_position.write() = Some(menu_position);
                *state.selection_coordinates.write() = coordinates;

                let map_changed = if let Some(info) = focus {
                    focus_map_object(map, &info, 16.0);
                    true
                } else {
                    false
                };

                Ok(ControllerResult {
                    map_changed,
                    ui_changed: true,
                })
            }

            clear
            @ (InteractionInput::ClearSelection | InteractionInput::ClearSelectionFromMap) => {
                log::info!("Clearing map selection");
                let state = self.map_state.read();
                if matches!(clear, InteractionInput::ClearSelectionFromMap) {
                    state.mark_empty_map_clicked();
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

            InteractionInput::SetDraftPoints { points } => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetDraftPoints { points },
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
                let msg = ChatMessage {
                    uid: short!().to_string(),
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

                #[cfg(target_os = "android")]
                {
                    use crate::{
                        camera::android::{GRPC_HOST, GRPC_PORT},
                        felrax_message::StreamTransport,
                    };

                    crate::camera::android::configure_camera(
                        fps as i32,
                        bitrate as i32,
                        width as i32,
                        height as i32,
                        front,
                        iframe as i32,
                    );
                    crate::camera::android::set_stream_groups(&self.camera_stream_groups);

                    let mode_str = match transport {
                        StreamTransport::RtpUdp => "RTP_UDP",
                        StreamTransport::Webrtc => "IROH",
                        _ => "IROH",
                    };

                    crate::camera::android::start_capture(&device_uid, mode_str);

                    self.broadcast_stream_announce_to(
                        &device_uid,
                        transport,
                        true,
                        &self.camera_stream_groups,
                    );
                }

                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    crate::camera::desktop::start_capture(camera_device, width, height, fps);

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

                #[cfg(target_os = "android")]
                {
                    use crate::felrax_message::StreamTransport;

                    let mode_str = match transport {
                        StreamTransport::RtpUdp => "RTP_UDP",
                        StreamTransport::Webrtc => "IROH",
                        _ => "IROH",
                    };

                    crate::camera::android::stop_capture(mode_str);
                    crate::camera::android::set_stream_groups(&[]);

                    self.broadcast_stream_announce_to(&device_uid, transport, false, &groups);
                }

                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    crate::camera::desktop::stop_capture();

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

fn visible_map_center(width: f64, height: f64) -> Point2 {
    let visible_size = visible_map_size(width, height);
    Point2::new(visible_size.x() * 0.5, visible_size.y() * 0.5)
}

fn visible_map_size(width: f64, height: f64) -> Point2 {
    if height > width {
        #[cfg(any(target_os = "android", feature = "android-preview"))]
        let panel_height_fraction = 0.50;

        #[cfg(not(any(target_os = "android", feature = "android-preview")))]
        let panel_height_fraction = 0.55;

        return Point2::new(width, height * (1.0 - panel_height_fraction));
    }

    #[cfg(any(target_os = "android", feature = "android-preview"))]
    let visible_width = width * (1.0 - 0.55);

    #[cfg(not(any(target_os = "android", feature = "android-preview")))]
    let visible_width = (width - 572.0_f64.min(width)).max(0.0);

    Point2::new(visible_width, height)
}

fn focus_map_object(map: &mut Map, info: &MapObjectInfo, max_zoom: f64) {
    let dpi = map.view().dpi_scale_factor().max(1.0) as f64;
    let threshold_resolution = crate::map::web_mercator_resolution_for_zoom(max_zoom, dpi);
    let (lat, lon, desired_resolution) = if let Some((min, max)) = info.projected_bounds() {
        let center = Point2::new((min.x() + max.x()) * 0.5, (min.y() + max.y()) * 0.5);
        let (lat, lon) = web_mercator_to_lat_lon(center);
        let size = map.view().size();
        let visible = visible_map_size(size.width(), size.height());
        let fit_resolution = ((max.x() - min.x()).abs() / (visible.x() * 0.78).max(1.0))
            .max((max.y() - min.y()).abs() / (visible.y() * 0.78).max(1.0))
            * dpi;
        (lat, lon, fit_resolution.max(threshold_resolution))
    } else {
        let Some((lat, lon)) = info.position() else {
            return;
        };
        (lat, lon, threshold_resolution)
    };

    let mut target = map
        .view()
        .clone()
        .with_position(&GeoPoint2d::latlon(lat, lon))
        .with_resolution(map.view().resolution().min(desired_resolution));
    let size = target.size();
    let view_center = Point2::new(size.half_width(), size.half_height());
    let visible_center = visible_map_center(size.width(), size.height());
    target = target.translate_by_pixels(view_center, visible_center);
    map.animate_to(target, Duration::from_millis(300));
    map.redraw();
}
