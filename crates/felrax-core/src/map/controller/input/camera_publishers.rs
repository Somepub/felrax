use crate::{
    camera::{
        VideoCodec,
        desktop_stream::{OfferPublisher, StreamStartedPublisher, ViewerAuthorizer},
        rtp::multicast_group_for,
    },
    envelope::EnvelopeBuilder,
    felrax_message::{CameraSignal, CameraSignalType, StreamAnnounce, StreamTransport},
    group::{GroupId, MemberStatus},
    map::controller::helpers,
    network::protocol_worker::{GroupMessageWorkerHandle, OutboundGroupMessage},
    profile::{ProfileHandle, ProfileStoreHandle},
};
use std::sync::Arc;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(super) fn desktop_camera_offer_publisher(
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
                    policy: helpers::command_publish_policy(&content, group_id, &identity.uid),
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
pub(super) fn desktop_camera_announce_publisher(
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
                multicast_group_for(&uid)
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
                    summary: helpers::command_log_summary(&content),
                    policy: helpers::command_publish_policy(&content, group_id, &identity.uid),
                    object_id: helpers::command_object_id(&content, &identity.uid),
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
pub(super) fn desktop_camera_viewer_authorizer(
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
                    .filter(|member| member.status == MemberStatus::Active)
                    .map(|member| member.signing_public_key)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        members.sort_unstable();
        members.dedup();
        members
    })
}
