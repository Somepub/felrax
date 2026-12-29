use super::{
    MonitorState, NetworkDirection, NetworkEvent, NetworkEventStatus, NetworkIngressSource,
    state::{discovery_identity_key, next_sequence, now_millis},
};
use crate::felrax_message;
use crate::{
    diagnostics::short_binary_id,
    felrax_discovery::{DiscoveryPacket, discovery_packet},
    felrax_message::{ApplicationContent, Envelope, command::Cmd, envelope},
    group::{GroupId, UNSET, decode_group_id},
    time::format_timestamp_local,
};
use prost::Message as _;

pub(super) fn event_from_envelope(
    state: &mut MonitorState,
    envelope: &Envelope,
    envelope_bytes: usize,
    direction: NetworkDirection,
    source: NetworkIngressSource,
    status: NetworkEventStatus,
    self_sent: bool,
) -> NetworkEvent {
    let metadata = message_metadata(envelope);
    NetworkEvent {
        sequence: next_sequence(state),
        observed_at_ms: now_millis(),
        message_id: short_binary_id(&envelope.transport_uid),
        direction,
        source,
        status,
        message_type: metadata.message_type,
        group_id: metadata.group_id,
        group_ids: metadata.group_ids,
        payload_bytes: payload_bytes(envelope),
        envelope_bytes,
        self_sent,
        protobuf_detail: metadata.protobuf_detail,
        transport_uid: envelope.transport_uid.clone(),
        discovery_key: discovery_identity_key(envelope),
    }
}

pub(super) struct EventMetadata {
    pub(super) message_type: String,
    pub(super) group_id: Option<GroupId>,
    pub(super) group_ids: Vec<GroupId>,
    pub(super) protobuf_detail: String,
}

pub(super) fn message_metadata(envelope: &Envelope) -> EventMetadata {
    let mut group_id = decode_group_id(&envelope.group_id).filter(|group_id| *group_id != UNSET);
    let mut group_ids = group_id.into_iter().collect::<Vec<_>>();
    let mut decoded_detail = None;
    let message_type = match envelope.body.as_ref() {
        Some(envelope::Body::Discovery(payload)) => {
            DiscoveryPacket::decode(payload.packet.as_slice())
                .ok()
                .map_or_else(
                    || "discovery/unknown".to_owned(),
                    |packet| {
                        decoded_detail = Some(discovery_packet_detail(&packet));
                        match packet.body.as_ref() {
                            Some(discovery_packet::Body::Announcement(_)) => {
                                "discovery/announcement"
                            }
                            Some(discovery_packet::Body::Invite(invite)) => {
                                group_id = decode_group_id(&invite.group_id);
                                group_ids = group_id.into_iter().collect();
                                if invite.roster_sync {
                                    "discovery/roster-sync"
                                } else {
                                    "discovery/invite"
                                }
                            }
                            Some(discovery_packet::Body::Presence(presence)) => {
                                group_ids = presence
                                    .group_ids
                                    .iter()
                                    .filter_map(|group_id| decode_group_id(group_id))
                                    .collect();
                                group_id = group_ids.first().copied();
                                "discovery/presence"
                            }
                            Some(discovery_packet::Body::InviteDecision(decision)) => {
                                group_id = decode_group_id(&decision.group_id);
                                group_ids = group_id.into_iter().collect();
                                "discovery/invite-decision"
                            }
                            Some(discovery_packet::Body::GroupEvent(event)) => {
                                group_id = decode_group_id(&event.group_id);
                                group_ids = group_id.into_iter().collect();
                                "discovery/group-event"
                            }
                            Some(discovery_packet::Body::Sealed(_)) => "discovery/sealed",
                            None => "discovery/unknown",
                        }
                        .to_owned()
                    },
                )
        }
        Some(envelope::Body::StaticGroup(_)) => "static/application".to_owned(),
        Some(envelope::Body::Transport(_)) => "transport/application".to_owned(),
        Some(envelope::Body::ReplayStatus(_)) => "control/replay-status".to_owned(),
        Some(envelope::Body::Ack(_)) => "control/ack".to_owned(),
        None => "empty".to_owned(),
    };
    let outer = envelope_protobuf_detail(envelope);
    let protobuf_detail = decoded_detail
        .map(|decoded| format!("{outer}\n\nDiscovery packet:\n{decoded}"))
        .unwrap_or(outer);
    EventMetadata {
        message_type,
        group_id,
        group_ids,
        protobuf_detail,
    }
}

fn envelope_protobuf_detail(envelope: &Envelope) -> String {
    let mut lines = vec![
        format!("Version: {}", envelope.version),
        format!("Transport ID: {}", compact_bytes(&envelope.transport_uid)),
        format!("Group ID: {}", compact_bytes(&envelope.group_id)),
    ];
    match envelope.body.as_ref() {
        Some(envelope::Body::Discovery(payload)) => {
            lines.push("Body: discovery".to_owned());
            lines.push(format!("Packet: {}", compact_bytes(&payload.packet)));
        }
        Some(envelope::Body::StaticGroup(payload)) => {
            lines.push("Body: static group".to_owned());
            lines.push(format!("Key ID: {}", compact_bytes(&payload.key_id)));
            lines.push(format!(
                "Sender: {}",
                compact_bytes(&payload.sender_device_id)
            ));
            lines.push(format!("Sequence: {}", payload.sequence));
            lines.push(format!(
                "Ciphertext: {}",
                compact_bytes(&payload.ciphertext)
            ));
        }
        Some(envelope::Body::Transport(payload)) => {
            lines.push("Body: transport".to_owned());
            lines.push(format!(
                "Sender: {}",
                compact_bytes(&payload.sender_device_id)
            ));
            lines.push(format!("Sequence: {}", payload.sequence));
            lines.push(format!("Payload: {}", compact_bytes(&payload.payload)));
        }
        Some(envelope::Body::ReplayStatus(payload)) => {
            lines.push("Body: replay status".to_owned());
            lines.push(format!("Active: {}", payload.active));
            lines.push(format!("Scanned: {}", payload.scanned));
            lines.push(format!("Total: {}", payload.total));
            if payload.server_total > 0 {
                lines.push(format!("Server total: {}", payload.server_total));
            }
        }
        Some(envelope::Body::Ack(payload)) => {
            lines.push("Body: acknowledgement".to_owned());
            lines.push(format!("Acknowledged ID: {}", compact_bytes(&payload.uid)));
            lines.push(format!("OK: {}", payload.ok));
        }
        None => lines.push("Body: none".to_owned()),
    }
    lines.join("\n")
}

fn discovery_packet_detail(packet: &DiscoveryPacket) -> String {
    let mut lines = vec![format!("Version: {}", packet.version)];
    match packet.body.as_ref() {
        Some(discovery_packet::Body::Announcement(announcement)) => {
            lines.push("Type: announcement".to_owned());
            lines.push(format!(
                "Discovery ID: {}",
                compact_bytes(&announcement.discovery_id)
            ));
            lines.push(format!("Name: {}", announcement.display_name));
            lines.push(format!(
                "Expires at: {}",
                format_timestamp_local(announcement.expires_at)
            ));
        }
        Some(discovery_packet::Body::Presence(presence)) => {
            lines.push("Type: presence".to_owned());
            lines.push(format!("Member ID: {}", compact_bytes(&presence.member_id)));
            lines.push(format!("Groups: {}", presence.group_ids.len()));
            lines.push(format!(
                "Observed at: {}",
                format_timestamp_local(presence.observed_at)
            ));
            lines.push(format!(
                "Expires at: {}",
                format_timestamp_local(presence.expires_at)
            ));
        }
        Some(discovery_packet::Body::Invite(invite)) => {
            lines.push(if invite.roster_sync {
                "Type: group roster sync".to_owned()
            } else {
                "Type: group invite".to_owned()
            });
            lines.push(format!("Group ID: {}", compact_bytes(&invite.group_id)));
            lines.push(format!("Group: {}", invite.group_name));
            lines.push(format!("Protocol: {:?}", invite.protocol));
            lines.push(format!("Members: {}", invite.members.len()));
            if invite.roster_sync {
                lines.push(format!(
                    "Mode: {}",
                    if invite.full_roster {
                        "full snapshot"
                    } else {
                        "delta"
                    }
                ));
                lines.push(format!("Roster revision: {}", invite.roster_revision));
                lines.push(format!(
                    "Removed members: {}",
                    invite.removed_device_ids.len()
                ));
            } else {
                lines.push(format!("Welcome: {} B", invite.welcome.len()));
                lines.push(format!(
                    "Key packages: {}",
                    invite.static_key_packages.len()
                ));
                lines.push(format!("Audit entries: {}", invite.audit_log.len()));
            }
            lines.push(format!(
                "Expires at: {}",
                format_timestamp_local(invite.expires_at)
            ));
        }
        Some(discovery_packet::Body::InviteDecision(decision)) => {
            lines.push("Type: invite decision".to_owned());
            lines.push(format!("Invite ID: {}", compact_bytes(&decision.invite_id)));
            lines.push(format!("Group ID: {}", compact_bytes(&decision.group_id)));
            lines.push(format!("Accepted: {}", decision.accepted));
            lines.push(format!(
                "Decided at: {}",
                format_timestamp_local(decision.decided_at)
            ));
        }
        Some(discovery_packet::Body::GroupEvent(event)) => {
            lines.push("Type: group event".to_owned());
            lines.push(format!("Group ID: {}", compact_bytes(&event.group_id)));
            lines.push(format!("Event: {:?}", event.event_type));
            lines.push(format!(
                "Occurred at: {}",
                format_timestamp_local(event.occurred_at)
            ));
        }
        Some(discovery_packet::Body::Sealed(sealed)) => {
            lines.push("Type: sealed".to_owned());
            lines.push(format!(
                "Target: {}",
                compact_bytes(&sealed.target_signing_public_key)
            ));
            lines.push(format!("Ciphertext: {} B", sealed.ciphertext.len()));
        }
        None => lines.push("Type: none".to_owned()),
    }
    lines.join("\n")
}

pub(super) fn application_protobuf_detail(
    content: &ApplicationContent,
    sequence: Option<u64>,
) -> String {
    let mut lines = vec![format!(
        "Sent at: {}",
        format_timestamp_local(content.sent_at)
    )];
    if let Some(sequence) = sequence {
        lines.push(format!("Sequence: {sequence}"));
    }
    let Some(command) = content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    else {
        lines.push("Command: none".to_owned());
        return lines.join("\n");
    };
    match command {
        Cmd::UpdatePli(update) => {
            lines.push("Command: PLI update".to_owned());
            if let Some(location) = update.location.as_ref() {
                lines.push(format!("Fix at: {}", format_timestamp_local(location.ts)));
                lines.push(format!(
                    "Location: {:.7}, {:.7}",
                    location.latitude_e7 as f64 / 10_000_000.0,
                    location.longitude_e7 as f64 / 10_000_000.0
                ));
                if !location.callsign.is_empty() {
                    lines.push(format!("Callsign: {}", location.callsign));
                }
            } else {
                lines.push("Location: unavailable".to_owned());
            }
        }
        Cmd::MoveFeature(move_feature) => {
            lines.push(format!("Command: move feature {}", move_feature.uid));
            lines.push(format!(
                "Location: {:.7}, {:.7}",
                move_feature.latitude_e7 as f64 / 10_000_000.0,
                move_feature.longitude_e7 as f64 / 10_000_000.0
            ));
        }
        Cmd::SendChatMessage(message) => {
            lines.push("Command: chat message".to_owned());
            if let Some(message) = message.message.as_ref() {
                lines.push(format!("Recipient: {}", message.recipient_uid));
                lines.push(format!("Text: {}", message.message));
            }
        }
        Cmd::SendPicture(picture) => {
            lines.push("Command: picture".to_owned());
            if let Some(picture) = picture.picture.as_ref() {
                if !picture.title.is_empty() {
                    lines.push(format!("Title: {}", picture.title));
                }
                lines.push(format!("Image: {}", compact_bytes(&picture.avif_data)));
            }
        }
        _ => lines.push(format!("Command: {}", application_message_type(content))),
    }
    lines.join("\n")
}

fn compact_bytes(bytes: &[u8]) -> String {
    let preview = bytes
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("<{} B · {}>", bytes.len(), preview)
}

pub(super) fn application_message_type(content: &ApplicationContent) -> String {
    match content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    {
        Some(Cmd::AddFeature(add)) => format!(
            "app/{}/add",
            add.feature.as_ref().map_or("feature", compact_feature_kind)
        ),
        Some(Cmd::UpdateFeature(update)) => format!(
            "app/{}/update",
            update
                .feature
                .as_ref()
                .map_or("feature", compact_feature_kind)
        ),
        Some(Cmd::MoveFeature(_)) => "app/feature/move".to_owned(),
        Some(Cmd::RemoveFeatures(_)) => "app/feature/remove".to_owned(),
        Some(Cmd::UpdatePli(_)) => "app/pli/update".to_owned(),
        Some(Cmd::SendChatMessage(_)) => "app/chat/send".to_owned(),
        Some(Cmd::SendPicture(_)) => "app/picture/send".to_owned(),
        Some(Cmd::UpdateStream(_)) => "app/stream/update".to_owned(),
        Some(Cmd::PublishCameraSignal(_)) => "app/camera/signal".to_owned(),
        Some(Cmd::AddTask(_)) => "app/task/add".to_owned(),
        Some(Cmd::UpdateTask(_)) => "app/task/update".to_owned(),
        Some(Cmd::RemoveTask(_)) => "app/task/remove".to_owned(),
        Some(Cmd::UnshareTask(_)) => "app/task/unshare".to_owned(),
        Some(Cmd::SetGroupMemberRole(_)) => "app/group/role".to_owned(),
        None => "app/unknown".to_owned(),
    }
}

fn compact_feature_kind(feature: &felrax_message::CompactFeature) -> &'static str {
    use crate::felrax_message::compact_feature::Geom;
    match feature.geom.as_ref() {
        Some(Geom::Dot(_)) => "marker",
        Some(Geom::Rectangle(_)) => "rectangle",
        Some(Geom::Circle(_)) => "circle",
        Some(Geom::Drawing(_)) => "drawing",
        Some(Geom::Text(_)) => "text",
        Some(Geom::Milsymbol(_)) => "milsymbol",
        Some(Geom::Milgraphic(_)) => "milgraphic",
        Some(Geom::PhosphorIcon(_)) => "phosphor-icon",
        Some(Geom::Image(_)) => "image",
        None => "feature",
    }
}

fn payload_bytes(envelope: &Envelope) -> usize {
    match envelope.body.as_ref() {
        Some(envelope::Body::Discovery(payload)) => payload.encoded_len(),
        Some(envelope::Body::StaticGroup(payload)) => payload.encoded_len(),
        Some(envelope::Body::Transport(payload)) => payload.encoded_len(),
        Some(envelope::Body::ReplayStatus(payload)) => payload.encoded_len(),
        Some(envelope::Body::Ack(payload)) => payload.encoded_len(),
        None => 0,
    }
}
