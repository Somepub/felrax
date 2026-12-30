//! Input handling for map controller.

use crate::tasks::Publication;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
mod camera_publishers;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use camera_publishers::{
    desktop_camera_announce_publisher, desktop_camera_offer_publisher,
    desktop_camera_viewer_authorizer,
};

use crate::{
    envelope,
    felrax_message::{Feature, StreamTransport},
    group::{GroupId, GroupProtocol, display_group_id},
    map::{
        MapClickContext, MapError, MapObjectInfo, TakDeliveryDestination,
        chat::ChatMessage,
        controller::{CameraInput, ChatInput, ControllerResult, MapController},
        renderer::{DraftGraphic, RenderEvent, RenderReceiver as _},
    },
    network::bus::PublishObserver,
    plugin::PluginCommand,
    tak::{
        TAK_BROADCAST_CHATROOM, is_tak_broadcast_chatroom, normalize_tak_chatroom,
        parse_tak_server_contact_chat_id, tak_server_contact_chat_id, tak_server_group_chat_id,
    },
    time::now_ts,
};
use galileo::Map;
use galileo_types::cartesian::Point2;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use std::sync::Arc;
use web_time::Instant;

#[cfg(target_os = "android")]
use crate::camera::android::{configure_camera, set_stream_groups, start_capture, stop_capture};

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use crate::camera::desktop::{
    start_streaming as desktop_start_streaming, stop_streaming as desktop_stop_streaming,
};

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use crate::camera::desktop_stream::DesktopStreamConfig;

#[derive(Debug, Clone)]
pub enum InputEvent {
    Task(Box<Publication>),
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
        /// Server-scoped room ID and selected recipient callsigns.
        geochat: Vec<(String, Vec<String>)>,
    },
    Remove {
        uid: String,
    },
    MirrorUpsert {
        info: Box<MapObjectInfo>,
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
    HitTestAndSelect {
        screen_position: Point2,
        coordinates: Option<(f64, f64)>,
        self_uid: String,
        enqueued_at: Instant,
        empty_click_context: Option<MapClickContext>,
        add_menu_on_empty: bool,
    },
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
        graphic: Option<DraftGraphic>,
    },
    SetDraftPreview {
        feature: Option<Feature>,
    },
    PreviewFeature {
        feature: Box<Feature>,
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
            InputEvent::Task(publication) => {
                if self.profile_store.is_hosted_view() {
                    if let Some((change, groups)) = publication.hosted_change {
                        self.profile_store
                            .forward_hosted_command(PluginCommand::ApplyHostedTask {
                                change,
                                groups,
                            });
                    }
                    return Ok(ControllerResult::changed());
                }
                self.profile_store.save();
                self.broadcast_to(&publication.groups, |identity, group, sequence| {
                    use crate::{envelope::EnvelopeBuilder, felrax_message::Command};
                    EnvelopeBuilder::command(
                        identity,
                        group,
                        sequence,
                        Command {
                            cmd: Some(publication.command.clone()),
                        },
                    )
                });
                Ok(ControllerResult::changed())
            }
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
                let marker_uid = parse_tak_server_contact_chat_id(&uid)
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

            ChatInput::HideTakRoom { uid, notify } => {
                let Some((server_id, name)) = crate::tak::parse_tak_server_group_chat_id(&uid)
                else {
                    return Ok(ControllerResult::unchanged());
                };
                let profile = self.profile.read();
                let handle = self.map_state.read().chat.clone();
                let mut chat = handle.write();
                if is_tak_broadcast_chatroom(name)
                    || chat.tak_room_hidden(&uid)
                    || chat.tak_room_removed(&uid)
                    || !chat.chats.contains_key(&uid)
                {
                    return Ok(ControllerResult::unchanged());
                }
                if let Some((roster, recipients)) = notify {
                    let cot = profile
                        .settings
                        .tak_servers
                        .iter()
                        .find(|s| s.id == server_id && s.enabled && s.send_to_tak)
                        .filter(|_| chat.tak_room_roster(&uid) == roster)
                        .and_then(|s| {
                            let callsign = s
                                .tak_callsign
                                .as_deref()
                                .filter(|v| !v.trim().is_empty())
                                .unwrap_or(&profile.identity.callsign);
                            crate::tak::encode_leave_notice(
                                &profile.identity.uid,
                                callsign,
                                (chat.tak_room_wire_id(&uid, name), name),
                                &roster,
                                &recipients,
                            )
                        });
                    if !self.send_tak_to_servers(cot, &[server_id.to_owned()]) {
                        chat.room_notice(format!(
                            "Could not queue leave notice for “{name}”. Group kept."
                        ));
                        return Ok(ControllerResult {
                            map_changed: false,
                            ui_changed: true,
                        });
                    }
                    chat.room_notice(format!("Left “{name}” locally. GeoChat notice queued."));
                } else {
                    chat.room_notice(format!("Removed “{name}” on this device only."));
                }
                drop(profile);
                chat.hide_room_locally(&uid);
                drop(chat);
                self.persist_chat_history_immediately(&uid);
                Ok(ControllerResult {
                    map_changed: false,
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

            ChatInput::SendTakRoom {
                uid,
                roster,
                recipients,
                text,
            } => {
                let Some((server_id, name)) = crate::tak::parse_tak_server_group_chat_id(&uid)
                else {
                    return Ok(ControllerResult::unchanged());
                };
                let profile = self.profile.read();
                let handle = self.map_state.read().chat.clone();
                let mut chat = handle.write();
                if chat.tak_room_removed(&uid)
                    || chat.tak_room_hidden(&uid)
                    || roster.is_empty()
                    || chat.tak_room_roster(&uid) != roster
                {
                    chat.room_notice(format!("“{name}” changed. Message not sent."));
                } else if let Some(server) = profile
                    .settings
                    .tak_servers
                    .iter()
                    .find(|s| s.id == server_id && s.enabled && s.send_to_tak)
                {
                    let callsign = server
                        .tak_callsign
                        .as_deref()
                        .filter(|v| !v.trim().is_empty())
                        .unwrap_or(&profile.identity.callsign);
                    let message_id = envelope::random_object_id();
                    let cot = crate::tak::encode_room_reply(
                        &profile.identity.uid,
                        callsign,
                        (chat.tak_room_wire_id(&uid, name), name),
                        &roster,
                        &recipients,
                        &message_id,
                        &text,
                    );
                    if self.send_tak_to_servers(cot, &[server_id.to_owned()]) {
                        chat.push_message(
                            uid.clone(),
                            ChatMessage {
                                uid: message_id,
                                text,
                                ts: now_ts().seconds.max(0) as u64,
                                from_self: true,
                                sender_uid: profile.identity.uid.clone(),
                                sender_name: callsign.to_owned(),
                            },
                        );
                    } else {
                        chat.room_notice(format!("Could not queue message to “{name}”."));
                    }
                } else {
                    chat.room_notice(format!(
                        "TAK sending disabled. Message to “{name}” not sent."
                    ));
                }
                drop(chat);
                drop(profile);
                self.persist_chat_history();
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
                participants,
                room_event,
                mut message,
            } => {
                let profile = self.profile.read();
                let identity = profile.identity.clone();
                let local_name = profile
                    .settings
                    .tak_servers
                    .iter()
                    .find(|s| s.id == server_id)
                    .and_then(|s| s.tak_callsign.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| identity.callsign.clone());
                let recipient_is_local = recipient_uid.as_deref().is_some_and(|recipient| {
                    recipient.eq_ignore_ascii_case(&identity.uid)
                        || recipient.eq_ignore_ascii_case(&identity.callsign)
                });
                let broadcast_room = recipient_uid
                    .as_deref()
                    .into_iter()
                    .chain(group_uid.as_deref())
                    .any(is_tak_broadcast_chatroom)
                    || (recipient_uid.is_none()
                        && chatroom.as_deref().is_some_and(is_tak_broadcast_chatroom));
                let conversation_id = if !server_id.is_empty() {
                    if broadcast_room {
                        tak_server_group_chat_id(&server_id, TAK_BROADCAST_CHATROOM)
                    } else if let Some(group_uid) = group_uid {
                        tak_server_group_chat_id(&server_id, &normalize_tak_chatroom(&group_uid))
                    } else {
                        tak_server_contact_chat_id(&server_id, &sender_uid)
                    }
                } else if recipient_is_local {
                    sender_uid.clone()
                } else if broadcast_room {
                    format!("takgroup:{TAK_BROADCAST_CHATROOM}")
                } else if let Some(group_uid) = group_uid {
                    let local_group_id = profile
                        .groups
                        .entries
                        .values()
                        .find(|group| group.name.eq_ignore_ascii_case(&group_uid))
                        .map(|group| display_group_id(group.id));
                    local_group_id.unwrap_or_else(|| {
                        format!("takgroup:{}", normalize_tak_chatroom(&group_uid))
                    })
                } else {
                    sender_uid.clone()
                };
                drop(profile);
                if let Some(child) = &room_event.delete_child {
                    let changed = self.map_state.read().chat.write().delete_tak_room(
                        &server_id,
                        child,
                        &sender_uid,
                        message.ts,
                    );
                    if changed {
                        self.persist_chat_history();
                    }
                    return Ok(ControllerResult {
                        map_changed: false,
                        ui_changed: changed,
                    });
                }
                message.sender_uid = sender_uid;
                message.sender_name = sender_name;
                message.from_self = false;
                let pushed = {
                    let state = self.map_state.read();
                    let mut chat = state.chat.write();
                    let latest = chat
                        .messages(&conversation_id)
                        .and_then(|m| m.iter().rev().find(|m| !m.from_self))
                        .is_none_or(|m| message.ts >= m.ts);
                    if !server_id.is_empty()
                        && conversation_id.starts_with("takgroup:")
                        && !broadcast_room
                    {
                        if chat.seen_uids.contains(&message.uid) {
                            return Ok(ControllerResult::unchanged());
                        }
                        if latest {
                            chat.apply_tak_room_event(
                                &conversation_id,
                                &room_event,
                                &message,
                                participants,
                                (&identity.uid, &local_name),
                            );
                        }
                        if chat.tak_room_removed(&conversation_id)
                            || chat.tak_room_hidden(&conversation_id)
                        {
                            drop(chat);
                            drop(state);
                            self.persist_chat_history();
                            return Ok(ControllerResult {
                                map_changed: false,
                                ui_changed: true,
                            });
                        }
                    }
                    chat.push_message(conversation_id.clone(), message)
                };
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
                self.persist_chat_history_immediately(&uid);
                let marker_uid = parse_tak_server_contact_chat_id(&uid)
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
                let uid = display_group_id(group_id);
                self.map_state.read().chat.write().mark_read(&uid);
                self.persist_chat_history_immediately(&uid);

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
                codec,
                width,
                height,
                fps,
                bitrate,
                iframe,
                front,
                #[cfg(not(target_os = "android"))]
                camera_device,
            } => {
                if !codec.is_enabled() {
                    log::warn!(
                        "Refusing to start camera stream: {} is disabled in this build",
                        codec.label()
                    );
                    return Ok(ControllerResult::unchanged());
                }
                let (identity, groups) = {
                    let profile = self.profile.read();
                    let groups = groups
                        .into_iter()
                        .filter(|group_id| {
                            profile.groups.send_group(*group_id).is_some_and(|group| {
                                transport != StreamTransport::RtpUdp
                                    || group.protocol == GroupProtocol::StaticGroupKey
                            })
                        })
                        .collect::<Vec<_>>();
                    (profile.identity.clone(), groups)
                };
                if groups.is_empty() {
                    log::warn!(
                        "Refusing to start camera stream without an eligible enabled channel"
                    );
                    return Ok(ControllerResult::unchanged());
                }
                self.camera_stream_groups = groups;
                let device_uid = identity.uid.clone();

                #[cfg(target_arch = "wasm32")]
                let _ = (
                    transport,
                    codec,
                    width,
                    height,
                    fps,
                    camera_device,
                    &device_uid,
                );

                #[cfg(not(target_os = "android"))]
                let _ = (bitrate, iframe, front);

                #[cfg(target_os = "android")]
                {
                    self.camera_offer_payload = None;
                    configure_camera(
                        fps as i32,
                        bitrate as i32,
                        width as i32,
                        height as i32,
                        front,
                        iframe as i32,
                        codec as i32,
                    );
                    set_stream_groups(&self.camera_stream_groups);

                    let mode = match transport {
                        StreamTransport::RtpUdp => "RTP_UDP",
                        StreamTransport::Iroh => "IROH",
                    };
                    start_capture(&device_uid, mode);

                    self.active_camera_stream = Some((device_uid.clone(), transport, codec));
                    self.last_camera_stream_announce_at = Some(web_time::Instant::now());
                    self.broadcast_stream_announce_to(
                        &device_uid,
                        transport,
                        codec,
                        true,
                        false,
                        &self.camera_stream_groups,
                    );
                    Ok(ControllerResult {
                        map_changed: false,
                        ui_changed: true,
                    })
                }

                #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
                {
                    let offer_payload = Arc::new(parking_lot::Mutex::new(None));
                    let viewer_authorizer = desktop_camera_viewer_authorizer(
                        self.profile.clone(),
                        self.camera_stream_groups.clone(),
                    );
                    let publish_offer = desktop_camera_offer_publisher(
                        self.profile.clone(),
                        self.protocol_worker.clone(),
                        self.camera_stream_groups.clone(),
                        codec,
                        offer_payload.clone(),
                    );
                    let publish_started = desktop_camera_announce_publisher(
                        self.profile_store.clone(),
                        self.profile.clone(),
                        self.protocol_worker.clone(),
                        self.camera_stream_groups.clone(),
                        device_uid.clone(),
                        transport,
                        codec,
                    );
                    if let Err(error) = desktop_start_streaming(DesktopStreamConfig {
                        camera_index: camera_device,
                        width,
                        height,
                        fps,
                        bitrate,
                        iframe_interval: iframe,
                        transport,
                        codec,
                        identity: identity.clone(),
                        viewer_authorizer,
                        publish_offer,
                        publish_started,
                    }) {
                        log::error!("Unable to start desktop camera stream: {error}");
                        self.camera_stream_groups.clear();
                        self.active_camera_stream = None;
                        self.camera_offer_payload = None;
                        self.last_camera_stream_announce_at = None;
                        return Ok(ControllerResult {
                            map_changed: false,
                            ui_changed: true,
                        });
                    }
                    self.active_camera_stream = Some((device_uid, transport, codec));
                    self.camera_offer_payload = Some(offer_payload);
                    self.last_camera_stream_announce_at = Some(web_time::Instant::now());
                    Ok(ControllerResult {
                        map_changed: false,
                        ui_changed: true,
                    })
                }

                #[cfg(not(any(
                    target_os = "android",
                    target_os = "windows",
                    target_os = "linux",
                    target_os = "macos"
                )))]
                {
                    self.camera_stream_groups.clear();
                    Ok(ControllerResult {
                        map_changed: false,
                        ui_changed: true,
                    })
                }
            }

            CameraInput::StopStreaming { transport, codec } => {
                let device_uid = self.profile.read().identity.uid.clone();
                let groups = std::mem::take(&mut self.camera_stream_groups);

                #[cfg(target_arch = "wasm32")]
                let _ = (transport, codec, &device_uid, &groups);

                #[cfg(target_os = "android")]
                {
                    let mode_str = match transport {
                        StreamTransport::RtpUdp => "RTP_UDP",
                        StreamTransport::Iroh => "IROH",
                    };

                    stop_capture(mode_str);
                    set_stream_groups(&[]);

                    self.broadcast_stream_announce_to(
                        &device_uid,
                        transport,
                        codec,
                        false,
                        false,
                        &groups,
                    );
                }

                #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
                {
                    desktop_stop_streaming();

                    self.broadcast_stream_announce_to(
                        &device_uid,
                        transport,
                        codec,
                        false,
                        false,
                        &groups,
                    );
                }

                self.active_camera_stream = None;
                self.camera_offer_payload = None;
                self.last_camera_stream_announce_at = None;
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
        }
    }
}
