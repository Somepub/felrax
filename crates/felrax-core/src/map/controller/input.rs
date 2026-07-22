use crate::{
    felrax_message::Feature,
    map::{
        MapError, MapObjectInfo, MapObjectPayload,
        chat::ChatMessage,
        controller::{
            ControllerResult, FeatureReceiver as _, MapController, camera::CameraInput,
            chat::ChatInput,
        },
        renderer::{RenderEvent, RenderReceiver as _},
    },
    time::now_ts,
};
use galileo::Map;
use galileo_types::{
    cartesian::Point2,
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
}

#[derive(Debug, Clone)]
pub enum FeatureInput {
    Add { feature: Feature },
    Remove { uid: String },
}

#[derive(Debug, Clone)]
pub enum InteractionInput {
    Select {
        uids: Vec<String>,
        screen_position: Point2,
    },
    ClearSelection,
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
        }
    }
}

impl MapController {
    fn add_feature(
        &mut self,
        map: &mut Map,
        feature: Feature,
    ) -> Result<ControllerResult, MapError> {
        let info = {
            let profile = self.profile.read();
            MapObjectInfo::feature(
                feature.clone(),
                now_ts().seconds.max(0) as u64,
                profile.identity.uid.clone(),
                profile.groups.active_send_groups(),
                true,
            )
        };

        self.broadcast_feature_added(feature.clone());
        match self.receive_feature(map, feature, true) {
            Ok(result) => {
                self.map_state.read().object_info.write().upsert(info);
                Ok(result)
            }
            Err(err) => {
                error!("Failed to add feature: {}", err);
                Err(err)
            }
        }
    }

    fn delete_object(&mut self, map: &mut Map, uid: String) -> Result<ControllerResult, MapError> {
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
                    self.broadcast_feature_removed(uid.clone());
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
                // A persisted local deletion may be replayed before object metadata arrives. Try
                // both renderer stores without publishing anything.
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

        Ok(result)
    }

    fn handle_feature(
        &mut self,
        map: &mut Map,
        event: FeatureInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            FeatureInput::Add { feature } => self.add_feature(map, feature),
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
            } => {
                log::info!(
                    "Applying map selection uids={uids:?}, screen_position={screen_position:?}"
                );
                let state = self.map_state.read();
                let center = if uids.len() == 1 {
                    state
                        .object_info
                        .read()
                        .get(&uids[0])
                        .and_then(MapObjectInfo::position)
                } else {
                    None
                };
                *state.selected_features.write() = uids;
                let menu_position = if center.is_some() {
                    let size = map.view().size();
                    Point2::new(size.half_width(), size.half_height())
                } else {
                    screen_position
                };
                *state.selection_screen_position.write() = Some(menu_position);

                let map_changed = if let Some((lat, lon)) = center {
                    map.animate_to(
                        map.view()
                            .clone()
                            .with_position(&GeoPoint2d::latlon(lat, lon)),
                        Duration::from_millis(300),
                    );
                    map.redraw();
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
                log::info!("Clearing map selection");
                let state = self.map_state.read();
                state.selected_features.write().clear();
                *state.selection_screen_position.write() = None;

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
                let profile = self.profile.read();
                let device_uid = profile.identity.uid.clone();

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

                    let mode_str = match transport {
                        StreamTransport::RtpUdp => "RTP_UDP",
                        StreamTransport::Webrtc => "IROH",
                        _ => "IROH",
                    };

                    crate::camera::android::start_capture(&device_uid, mode_str);

                    self.broadcast_stream_announce(&device_uid, transport, true);
                }

                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    crate::camera::desktop::start_capture(camera_device, width, height, fps);

                    self.broadcast_stream_announce(&device_uid, transport, true);
                }

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            CameraInput::StopStreaming { transport } => {
                let profile = self.profile.read();
                let device_uid = profile.identity.uid.clone();

                #[cfg(target_os = "android")]
                {
                    use crate::felrax_message::StreamTransport;

                    let mode_str = match transport {
                        StreamTransport::RtpUdp => "RTP_UDP",
                        StreamTransport::Webrtc => "IROH",
                        _ => "IROH",
                    };

                    crate::camera::android::stop_capture(mode_str);

                    self.broadcast_stream_announce(&device_uid, transport, false);
                }

                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    crate::camera::desktop::stop_capture();

                    self.broadcast_stream_announce(&device_uid, transport, false);
                }

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
        }
    }
}
