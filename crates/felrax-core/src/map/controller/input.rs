//! Input handling for map controller.

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use crate::camera::VideoCodec;
#[cfg(target_os = "android")]
use crate::camera::android::{configure_camera, set_stream_groups, start_capture, stop_capture};
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use crate::camera::desktop::{
    start_streaming as desktop_start_streaming, stop_streaming as desktop_stop_streaming,
};
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use crate::camera::desktop_stream::{
    DesktopStreamConfig, OfferPublisher, StreamStartedPublisher, ViewerAuthorizer,
};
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
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::{CameraMediaKind, CameraSignal, CameraSignalType, StreamAnnounce},
    network::protocol_worker::{GroupMessageWorkerHandle, OutboundGroupMessage},
    profile::{ProfileHandle, ProfileStoreHandle},
};
use galileo::Map;
use galileo_types::cartesian::Point2;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use std::sync::Arc;
use web_time::Instant;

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
        graphic_sidc: Option<String>,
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
                self.persist_chat_history_immediately(&uid);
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
                                    || group.protocol == crate::group::GroupProtocol::StaticGroupKey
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
                    return Ok(ControllerResult {
                        map_changed: false,
                        ui_changed: true,
                    });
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

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn desktop_camera_offer_publisher(
    profile: ProfileHandle,
    protocol_worker: GroupMessageWorkerHandle,
    groups: Vec<GroupId>,
    codec: VideoCodec,
    offer_payload: Arc<parking_lot::Mutex<Option<String>>>,
) -> OfferPublisher {
    Arc::new(move |payload| {
        *offer_payload.lock() = Some(payload.clone());
        let now_ms = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let (identity, destinations) = {
            let profile = profile.read();
            let destinations = groups
                .iter()
                .filter_map(|group_id| {
                    profile.groups.send_group(*group_id).map(|group| {
                        (
                            group.id,
                            group.name.clone(),
                            group.key_epoch,
                            group.protocol,
                        )
                    })
                })
                .collect::<Vec<_>>();
            (profile.identity.clone(), destinations)
        };
        let signal = CameraSignal {
            from_uid: identity.uid.clone(),
            to_uid: String::new(),
            r#type: CameraSignalType::Offer as i32,
            payload,
            ts_ms: now_ms,
            video_codec: codec as i32,
            media_kind: CameraMediaKind::Video as i32,
        };
        let messages = destinations
            .into_iter()
            .map(|(group_id, group_name, epoch, protocol)| {
                let content =
                    EnvelopeBuilder::camera_signal_command(&identity, group_id, 0, signal.clone());
                OutboundGroupMessage {
                    group_id,
                    group_name,
                    protocol,
                    epoch,
                    summary: "action=send kind=camera-offer".to_owned(),
                    policy: super::helpers::command_publish_policy(
                        &content,
                        group_id,
                        &identity.uid,
                    ),
                    content,
                    sequence: 0,
                    publication: None,
                    object_id: None,
                    is_pli: false,
                }
            })
            .collect();
        if !protocol_worker.submit_group_messages(messages) {
            log::error!("Failed to queue desktop camera offer");
        }
    })
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn desktop_camera_announce_publisher(
    profile_store: ProfileStoreHandle,
    profile: ProfileHandle,
    protocol_worker: GroupMessageWorkerHandle,
    groups: Vec<GroupId>,
    uid: String,
    transport: StreamTransport,
    codec: VideoCodec,
) -> StreamStartedPublisher {
    Arc::new(move || {
        if profile_store.is_hosted_view() {
            return;
        }
        let (identity, destinations) = {
            let profile = profile.read();
            let destinations = groups
                .iter()
                .filter_map(|group_id| {
                    profile.groups.send_group(*group_id).map(|group| {
                        (
                            group.id,
                            group.name.clone(),
                            group.key_epoch,
                            group.protocol,
                        )
                    })
                })
                .collect::<Vec<_>>();
            (profile.identity.clone(), destinations)
        };
        let stream = StreamAnnounce {
            stream_uid: uid.clone(),
            active: true,
            transport: transport as i32,
            stream_url: String::new(),
            multicast_group: if transport == StreamTransport::RtpUdp {
                crate::camera::rtp::multicast_group_for(&uid)
            } else {
                String::new()
            },
            rtp_port: if transport == StreamTransport::RtpUdp {
                5004
            } else {
                0
            },
            sender_ip: String::new(),
            video_codec: codec as i32,
            lease_renewal: false,
        };
        let messages = destinations
            .into_iter()
            .map(|(group_id, group_name, epoch, protocol)| {
                let content = EnvelopeBuilder::stream_announce_command(
                    &identity,
                    group_id,
                    0,
                    stream.clone(),
                );
                OutboundGroupMessage {
                    group_id,
                    group_name,
                    protocol,
                    epoch,
                    summary: super::helpers::command_log_summary(&content),
                    policy: super::helpers::command_publish_policy(
                        &content,
                        group_id,
                        &identity.uid,
                    ),
                    object_id: super::helpers::command_object_id(&content, &identity.uid),
                    content,
                    sequence: 0,
                    publication: None,
                    is_pli: false,
                }
            })
            .collect::<Vec<_>>();
        if !messages.is_empty() && !protocol_worker.submit_group_messages(messages) {
            log::error!("Failed to queue desktop camera stream announcement");
        }
    })
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn desktop_camera_viewer_authorizer(
    profile: ProfileHandle,
    groups: Vec<GroupId>,
) -> ViewerAuthorizer {
    Arc::new(move || {
        let profile = profile.read();
        let mut members = groups
            .iter()
            .filter_map(|group_id| profile.groups.send_group(*group_id))
            .flat_map(|group| {
                group
                    .members
                    .values()
                    .filter(|member| member.status == crate::group::MemberStatus::Active)
                    .map(|member| member.signing_public_key)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        members.sort_unstable();
        members.dedup();
        members
    })
}
