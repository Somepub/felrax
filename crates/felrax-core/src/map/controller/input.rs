//! Input handling for map controller.

#[cfg(target_os = "android")]
use crate::camera::android::{configure_camera, set_stream_groups, start_capture, stop_capture};
#[cfg(any(target_os = "windows", target_os = "linux"))]
#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::camera::desktop::stop_capture;
use crate::{
    envelope,
    felrax_message::{Feature, StreamTransport},
    group::{GroupId, display_group_id},
    map::{
        MapClickContext, MapError, MapObjectInfo, TakDeliveryDestination,
        chat::ChatMessage,
        controller::{CameraInput, ChatInput, ControllerResult, MapController},
        renderer::{RenderEvent, RenderReceiver as _},
    },
    network::bus::PublishObserver,
    plugin::PluginCommand,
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
    SendToTak {
        uid: String,
        destinations: Vec<TakDeliveryDestination>,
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
    PublishPliAppearance,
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
        connect_draft_points: bool,
        graphic_sidc: Option<String>,
        graphic_label: Option<String>,
        graphic_stroke: Option<String>,
        graphic_fill: Option<String>,
        graphic_stroke_width: Option<f32>,
    },
    SetDraftPreview {
        feature: Option<Feature>,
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
    fn handle_chat(
        &mut self,
        map: &mut Map,
        event: ChatInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            ChatInput::Open { uid } => {
                self.map_state.read().chat.write().active_uid = Some(uid.clone());
                let marker_uid = crate::tak::parse_tak_server_contact_chat_id(&uid)
                    .map(|(_, contact_uid)| format!("tak:{contact_uid}"))
                    .unwrap_or_else(|| uid.clone());

                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetPliUnread {
                        uid: marker_uid,
                        unread: false,
                    },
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
                    sender_uid: self.profile.read().identity.uid.clone(),
                    sender_name: self.profile.read().identity.callsign.clone(),
                };

                self.map_state
                    .read()
                    .chat
                    .write()
                    .push_message(to_uid.clone(), msg.clone());
                self.persist_chat_history();

                self.broadcast_chat_message(to_uid, text, msg.uid);

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            ChatInput::SendGroupMessage { group_id, text } => {
                if self.profile_store.is_hosted_view() {
                    self.profile_store.forward_hosted_command(
                        PluginCommand::SendGroupChatMessage {
                            group_id: display_group_id(group_id),
                            text,
                        },
                    );
                    return Ok(ControllerResult::unchanged());
                }

                let msg = ChatMessage {
                    uid: envelope::random_object_id(),
                    text: text.clone(),
                    ts: now_ts().seconds as u64,
                    from_self: true,
                    sender_uid: self.profile.read().identity.uid.clone(),
                    sender_name: self.profile.read().identity.callsign.clone(),
                };
                let conversation_id = display_group_id(group_id);

                self.map_state
                    .read()
                    .chat
                    .write()
                    .push_message(conversation_id, msg.clone());
                self.persist_chat_history();
                self.broadcast_group_chat_message(group_id, text, msg.uid);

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

            ChatInput::ReceiveTakMessage {
                server_id,
                sender_uid,
                sender_name,
                recipient_uid,
                chatroom,
                group_uid,
                mut message,
            } => {
                let profile = self.profile.read();
                let identity = profile.identity.clone();
                let recipient_is_local = recipient_uid.as_deref().is_some_and(|recipient| {
                    recipient.eq_ignore_ascii_case(&identity.uid)
                        || recipient.eq_ignore_ascii_case(&identity.callsign)
                });
                let broadcast_room = recipient_uid
                    .as_deref()
                    .into_iter()
                    .chain(group_uid.as_deref())
                    .any(crate::tak::is_tak_broadcast_chatroom)
                    || (recipient_uid.is_none()
                        && chatroom
                            .as_deref()
                            .is_some_and(crate::tak::is_tak_broadcast_chatroom));
                let conversation_id = if !server_id.is_empty() {
                    if broadcast_room {
                        crate::tak::tak_server_group_chat_id(
                            &server_id,
                            crate::tak::TAK_BROADCAST_CHATROOM,
                        )
                    } else if let Some(group_uid) = group_uid {
                        crate::tak::tak_server_group_chat_id(
                            &server_id,
                            &crate::tak::normalize_tak_chatroom(&group_uid),
                        )
                    } else {
                        crate::tak::tak_server_contact_chat_id(&server_id, &sender_uid)
                    }
                } else if recipient_is_local {
                    sender_uid.clone()
                } else if broadcast_room {
                    format!("takgroup:{}", crate::tak::TAK_BROADCAST_CHATROOM)
                } else if let Some(group_uid) = group_uid {
                    let local_group_id = profile
                        .groups
                        .entries
                        .values()
                        .find(|group| group.name.eq_ignore_ascii_case(&group_uid))
                        .map(|group| display_group_id(group.id));
                    local_group_id.unwrap_or_else(|| {
                        format!(
                            "takgroup:{}",
                            crate::tak::normalize_tak_chatroom(&group_uid)
                        )
                    })
                } else {
                    sender_uid.clone()
                };
                drop(profile);
                message.sender_uid = sender_uid;
                message.sender_name = sender_name;
                message.from_self = false;
                let pushed = self
                    .map_state
                    .read()
                    .chat
                    .write()
                    .push_message(conversation_id.clone(), message);
                if !pushed {
                    return Ok(ControllerResult::unchanged());
                }
                self.persist_chat_history();
                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetPliUnread {
                        uid: conversation_id,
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
                self.persist_chat_history_immediately();
                let marker_uid = crate::tak::parse_tak_server_contact_chat_id(&uid)
                    .map(|(_, contact_uid)| format!("tak:{contact_uid}"))
                    .unwrap_or_else(|| uid.clone());

                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetPliUnread {
                        uid: marker_uid,
                        unread: false,
                    },
                )?;

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: true,
                })
            }

            ChatInput::MarkGroupRead { group_id } => {
                self.map_state
                    .read()
                    .chat
                    .write()
                    .mark_read(&display_group_id(group_id));
                self.persist_chat_history_immediately();

                Ok(ControllerResult {
                    map_changed: false,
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
                        .filter(|group_id| {
                            profile.groups.send_group(*group_id).is_some_and(|group| {
                                transport != StreamTransport::RtpUdp
                                    || group.protocol == crate::group::GroupProtocol::StaticGroupKey
                            })
                        })
                        .collect::<Vec<_>>();
                    (profile.identity.uid.clone(), groups)
                };
                if groups.is_empty() {
                    log::warn!(
                        "Refusing to start camera stream without an eligible enabled channel"
                    );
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

                    let mode = match transport {
                        StreamTransport::RtpUdp => "RTP_UDP",
                        StreamTransport::Iroh => "IROH",
                    };
                    start_capture(&device_uid, mode);

                    self.broadcast_stream_announce_to(
                        &device_uid,
                        transport,
                        true,
                        &self.camera_stream_groups,
                    );
                }

                #[cfg(any(target_os = "windows", target_os = "linux"))]
                {
                    let _ = (camera_device, width, height, fps, &device_uid);
                    log::warn!(
                        "Desktop camera sending is not implemented; refusing to announce a stream"
                    );
                    self.camera_stream_groups.clear();
                    return Ok(ControllerResult {
                        map_changed: false,
                        ui_changed: true,
                    });
                }

                #[cfg(not(any(target_os = "windows", target_os = "linux")))]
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
                        StreamTransport::Iroh => "IROH",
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
