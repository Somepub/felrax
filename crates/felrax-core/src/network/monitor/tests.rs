use super::details::{application_protobuf_detail, message_metadata};
use super::{
    ApplicationContent, EVENT_CAPACITY, Envelope, NetworkEventStatus, NetworkIngressSource,
    NetworkMonitor,
};
use crate::{
    envelope::EnvelopeBuilder,
    felrax_discovery::{DiscoveryPacket, GroupInvite, GroupPresence, discovery_packet},
    felrax_message::{
        Command, DiscoveryPayload, Picture, SendPicture, StaticGroupPayload, UpdatePli, Version,
        command::Cmd, envelope::Body,
    },
    group::{UNSET, encode_group_id},
};
use prost::Message as _;

#[test]
fn monitor_is_bounded_but_totals_cover_all_events() {
    let monitor = NetworkMonitor::default();
    for index in 0..EVENT_CAPACITY + 10 {
        let mut envelope = EnvelopeBuilder::static_group(
            7,
            StaticGroupPayload {
                ciphertext: vec![index as u8],
                ..Default::default()
            },
        );
        envelope.transport_uid = index.to_be_bytes().to_vec();
        let size = envelope.encoded_len();
        monitor.record_inbound(&envelope, size, NetworkIngressSource::Stream);
    }

    let snapshot = monitor.snapshot();
    assert_eq!(snapshot.events.len(), EVENT_CAPACITY);
    assert_eq!(snapshot.totals.inbound_count, (EVENT_CAPACITY + 10) as u64);
    assert_eq!(snapshot.totals.omitted_events, 10);
}

#[test]
fn stream_echo_of_known_outbound_message_is_marked_self_sent() {
    let monitor = NetworkMonitor::default();
    let envelope = EnvelopeBuilder::static_group(
        7,
        StaticGroupPayload {
            ciphertext: vec![1],
            ..Default::default()
        },
    );
    let size = envelope.encoded_len();
    monitor.record_outbound(
        &envelope,
        size,
        NetworkEventStatus::Delivered { transports: 1 },
    );
    monitor.record_inbound(&envelope, size, NetworkIngressSource::Stream);

    let snapshot = monitor.snapshot();
    assert!(snapshot.events.last().unwrap().self_sent);
}

#[test]
fn decoded_application_annotation_exposes_specific_type_group_and_content() {
    let monitor = NetworkMonitor::default();
    let envelope = EnvelopeBuilder::static_group(
        7,
        StaticGroupPayload {
            ciphertext: vec![1, 2, 3],
            ..Default::default()
        },
    );
    monitor.record_outbound(
        &envelope,
        envelope.encoded_len(),
        NetworkEventStatus::Delivered { transports: 1 },
    );
    let content = ApplicationContent {
        sent_at: 10,
        command: Some(Command {
            cmd: Some(Cmd::UpdatePli(UpdatePli { location: None })),
        }),
    };
    monitor.annotate_application(&envelope.transport_uid, 7, &content, 11);
    monitor.record_inbound(
        &envelope,
        envelope.encoded_len(),
        NetworkIngressSource::Stream,
    );

    let snapshot = monitor.snapshot();
    let event = snapshot.events.last().unwrap();
    assert!(event.self_sent);
    assert_eq!(event.message_type, "app/pli/update");
    assert_eq!(event.group_id, Some(7));
    assert!(event.protobuf_detail.contains("Command: PLI update"));
    assert!(event.protobuf_detail.contains("Sequence: 11"));
}

#[test]
fn discovery_presence_reports_its_group_and_uses_compact_details() {
    let group_id = 77;
    let second_group_id = 88;
    let packet = DiscoveryPacket {
        version: 1,
        body: Some(discovery_packet::Body::Presence(GroupPresence {
            group_ids: vec![encode_group_id(group_id), encode_group_id(second_group_id)],
            member_id: vec![0xbb; 8],
            ..Default::default()
        })),
    };
    let envelope = Envelope {
        version: Version::Version1.into(),
        transport_uid: vec![1; 8],
        group_id: encode_group_id(UNSET),
        body: Some(Body::Discovery(DiscoveryPayload {
            packet: packet.encode_to_vec(),
        })),
    };
    let metadata = message_metadata(&envelope);

    assert_eq!(metadata.message_type, "discovery/presence");
    assert_eq!(metadata.group_id, Some(group_id));
    assert_eq!(metadata.group_ids, vec![group_id, second_group_id]);
    assert!(
        metadata
            .protobuf_detail
            .contains("Member ID: <8 B · bbbbbbbb>")
    );
    assert!(metadata.protobuf_detail.contains("Type: presence"));
    assert!(!metadata.protobuf_detail.contains("187,\n"));
}

#[test]
fn discovery_roster_sync_is_labeled_and_explains_snapshot_size() {
    let group_id = 77;
    let packet = DiscoveryPacket {
        version: 1,
        body: Some(discovery_packet::Body::Invite(GroupInvite {
            group_id: encode_group_id(group_id),
            group_name: "Alpha".to_owned(),
            roster_sync: true,
            full_roster: true,
            roster_revision: 9,
            ..Default::default()
        })),
    };
    let envelope = Envelope {
        version: Version::Version1.into(),
        transport_uid: vec![2; 8],
        group_id: encode_group_id(UNSET),
        body: Some(Body::Discovery(DiscoveryPayload {
            packet: packet.encode_to_vec(),
        })),
    };
    let metadata = message_metadata(&envelope);

    assert_eq!(metadata.message_type, "discovery/roster-sync");
    assert_eq!(metadata.group_id, Some(group_id));
    assert!(metadata.protobuf_detail.contains("Type: group roster sync"));
    assert!(metadata.protobuf_detail.contains("Mode: full snapshot"));
    assert!(metadata.protobuf_detail.contains("Roster revision: 9"));
}

#[test]
fn picture_details_do_not_expand_binary_payloads() {
    let content = ApplicationContent {
        command: Some(Command {
            cmd: Some(Cmd::SendPicture(SendPicture {
                picture: Some(Picture {
                    title: "full title remains visible".to_owned(),
                    avif_data: vec![0xab; 10_000],
                    ..Default::default()
                }),
            })),
        }),
        ..Default::default()
    };
    let detail = application_protobuf_detail(&content, None);

    assert!(detail.contains("full title remains visible"));
    assert!(detail.contains("<10000 B · abababab>"));
    assert!(detail.len() < 2_000);
}
