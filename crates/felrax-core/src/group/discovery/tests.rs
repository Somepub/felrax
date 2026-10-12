use super::presence::presence_signing_bytes;
use super::*;

const DISCOVERY_A: &str = "00000000-0000-0000-0000-000000000001";
const DISCOVERY_B: &str = "00000000-0000-0000-0000-000000000002";
const INVITE_A: &str = "00000000-0000-0000-0000-000000000003";

fn nearby(identity: &Identity, discovery_id: &str, expires_at: u64) -> NearbyDevice {
    let mut device = NearbyDevice {
        discovery_id: discovery_id.to_owned(),
        device_id: identity.device_id().to_owned(),
        display_name: identity.callsign.clone(),
        signing_public_key: [0; 32],
        encryption_public_key: [0; 32],
        capabilities: vec!["network".to_owned(), "presence".to_owned()],
        expires_at,
        signature: Vec::new(),
    };
    device.sign(identity);
    device
}

fn encoded_sizes(body: discovery_packet::Body) -> (usize, usize) {
    let packet = DiscoveryPacket {
        version: 1,
        body: Some(body),
    };
    let envelope = Envelope {
        version: Version::Version1 as i32,
        transport_uid: vec![8; 8],
        group_id: Vec::new(),
        body: Some(envelope::Body::Discovery(DiscoveryPayload {
            packet: packet.encode_to_vec(),
        })),
    };
    (packet.encoded_len(), envelope.encoded_len())
}

#[test]
fn announcement_signature_binds_identity_and_contents() {
    let identity = Identity::generate();

    let mut device = nearby(&identity, DISCOVERY_A, 100);

    assert!(device.verify());

    device.display_name.push_str(" tampered");

    assert!(!device.verify());
}

#[test]
fn a_new_discovery_id_replaces_the_same_device() {
    let identity = Identity::generate();
    let mut registry = DiscoveryRegistry::default();
    registry.announce(nearby(&identity, DISCOVERY_A, 200));
    registry.announce(nearby(&identity, DISCOVERY_B, 300));

    let visible = registry.visible(100);
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].discovery_id, DISCOVERY_B);
}

#[test]
fn an_older_announcement_cannot_restore_a_stale_callsign() {
    let mut identity = Identity::generate();
    identity.callsign = "A4".to_owned();
    let mut registry = DiscoveryRegistry::default();

    registry.announce(nearby(&identity, DISCOVERY_B, 300));

    identity.callsign = "MkAndroid".to_owned();
    registry.announce(nearby(&identity, DISCOVERY_A, 200));

    let visible = registry.visible(100);
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].discovery_id, DISCOVERY_B);
    assert_eq!(visible[0].display_name, "A4");
}

#[test]
fn recurring_announcement_envelope_stays_small() {
    use crate::felrax_discovery::DeviceAnnouncement;

    let identity = Identity::generate();
    let device = nearby(&identity, "00000000-0000-0000-0000-000000000000", 700);
    let (packet_size, envelope_size) =
        encoded_sizes(discovery_packet::Body::Announcement(DeviceAnnouncement {
            discovery_id: uuid_bytes(&device.discovery_id).unwrap(),
            display_name: device.display_name,
            signing_public_key: device.signing_public_key.to_vec(),
            encryption_public_key: device.encryption_public_key.to_vec(),
            capability_flags: capability_flags(&device.capabilities),
            expires_at: device.expires_at,
            signature: device.signature,
        }));

    println!(
        "discovery packet={} envelope={}",
        packet_size, envelope_size
    );
    assert!(packet_size <= 180);
    assert!(envelope_size <= 200);
}

#[test]
fn fallback_presence_envelope_stays_radio_small() {
    let identity = Identity::generate();
    let mut presence = WireGroupPresence {
        group_ids: vec![42_u128.to_be_bytes().to_vec()],
        member_id: member_fingerprint(&identity.signing_public_key()).to_vec(),
        observed_at: 700,
        expires_at: 880,
        display_name: identity.callsign.clone(),
        signature: Vec::new(),
    };
    presence.signature = identity
        .sign_bytes(&presence_signing_bytes(&presence))
        .to_vec();
    assert!(verify_group_presence(
        &presence,
        &identity.signing_public_key()
    ));
    let mut tampered = presence.clone();
    tampered.expires_at -= 1;
    assert!(!verify_group_presence(
        &tampered,
        &identity.signing_public_key()
    ));
    let (packet_size, envelope_size) = encoded_sizes(discovery_packet::Body::Presence(presence));

    println!(
        "fallback presence packet={} envelope={}",
        packet_size, envelope_size
    );
    assert!(packet_size <= 128);
    assert!(envelope_size <= 150);
}

#[test]
fn presence_batches_are_sorted_deduplicated_and_radio_bounded() {
    let identity = Identity::generate();
    let group_ids = (1_u128..=100).rev().chain([42, 42]);
    let packets = group_presence_packets(&identity, group_ids, 1_787_432_849);

    assert_eq!(packets.len(), 7);
    let decoded = packets
        .iter()
        .flat_map(|presence| {
            assert!(verify_group_presence(
                presence,
                &identity.signing_public_key()
            ));
            let (_, envelope_size) =
                encoded_sizes(discovery_packet::Body::Presence(presence.clone()));
            assert!(envelope_size <= 420);
            decode_presence_group_ids(presence).unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(decoded, (1_u128..=100).collect::<Vec<_>>());

    let batched_bytes = packets
        .into_iter()
        .map(|presence| encoded_sizes(discovery_packet::Body::Presence(presence)).1)
        .sum::<usize>();
    let individual_bytes = (1_u128..=100)
        .map(|group_id| {
            let presence = group_presence_packets(&identity, [group_id], 1_787_432_849)
                .pop()
                .unwrap();
            encoded_sizes(discovery_packet::Body::Presence(presence)).1
        })
        .sum::<usize>();
    assert!(batched_bytes * 3 < individual_bytes);
}

#[test]
fn invite_signature_binds_welcome_and_group_metadata() {
    let identity = Identity::generate();
    let invited_identity = Identity::generate();

    let owner = GroupMember::from_identity(&identity, MemberRole::Owner);
    let mut invited = GroupMember::from_identity(&invited_identity, MemberRole::Member);
    invited.status = MemberStatus::Pending;
    invited.invite_id = Some(INVITE_A.to_owned());

    let mut invite = NearbyInviteRequest {
        request_id: "local-request".to_owned(),
        invite_id: INVITE_A.to_owned(),
        discovery_id: DISCOVERY_A.to_owned(),
        group_id: 42,
        welcome: vec![3, 4],
        group_name: "Alpha".to_owned(),
        owner_device_id: identity.device_id().to_owned(),
        members: BTreeMap::from([
            (owner.device_id.clone(), owner),
            (invited.device_id.clone(), invited),
        ]),
        sender_device_id: String::new(),
        sender_signing_public_key: [0; 32],
        target_signing_public_key: invited_identity.signing_public_key(),
        expires_at: time::now_ts().seconds.max(0) as u64 + 600,
        protocol: group::GroupProtocol::StaticGroupKey,
        static_key_packages: Vec::new(),
        roster_sync: false,
        audit_log: vec![group::GroupAuditEntry {
            id: "audit-1".to_owned(),
            action: group::GroupAuditAction::MemberInvited,
            actor_device_id: identity.device_id().to_owned(),
            actor_display_name: identity.callsign.clone(),
            target_device_id: invited_identity.device_id().to_owned(),
            target_display_name: invited_identity.callsign.clone(),
            previous_role: None,
            role: None,
            timestamp: 1,
        }],
        signature: Vec::new(),
    };

    invite.sign(&identity);

    assert!(invite.verify());
    let proto = invite.to_proto().unwrap();
    assert_eq!(proto.group_id, 42_u128.to_be_bytes());
    assert_eq!(proto.members.len(), 2);
    assert!(proto.members.iter().any(|member| member.role == 1));
    assert!(
        proto
            .members
            .iter()
            .any(|member| member.invite_id == INVITE_A)
    );

    invite.request_id = "transport-generated-request".to_owned();

    assert!(invite.verify());

    let mut tampered = invite.clone();
    tampered.group_name = "Tampered".to_owned();
    assert!(!tampered.verify());

    let mut tampered = invite.clone();
    tampered.audit_log[0].target_display_name = "Forged callsign".to_owned();
    assert!(!tampered.verify());

    let mut tampered = invite.clone();
    tampered
        .members
        .get_mut(identity.device_id())
        .unwrap()
        .display_name = "Forged callsign".to_owned();
    assert!(!tampered.verify());

    let mut roster = invite.clone();
    roster.roster_sync = true;
    let member = roster
        .members
        .get_mut(invited_identity.device_id())
        .unwrap();
    member.status = MemberStatus::Active;
    member.invite_id = None;
    roster.sign(&identity);
    assert!(roster.verify());
    assert!(roster.to_proto().unwrap().roster_sync);

    let mut tampered = invite;
    tampered.expires_at += 1;
    assert!(!tampered.verify());
}

#[test]
fn invite_decision_is_small_and_binds_the_result() {
    let identity = Identity::generate();
    let mut decision = InviteDecision {
        invite_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
        group_id: 42_u128.to_be_bytes().to_vec(),
        accepted: true,
        decided_at: 100,
        expires_at: 160,
        signing_public_key: Vec::new(),
        signature: Vec::new(),
    };
    decision.sign(&identity);

    assert!(decision.verify(101));
    let (_, envelope_size) =
        encoded_sizes(discovery_packet::Body::InviteDecision(decision.clone()));
    assert!(envelope_size <= 320);

    decision.accepted = false;
    assert!(!decision.verify(101));
}

#[test]
fn group_event_is_compact_signed_and_tamper_evident() {
    use crate::felrax_discovery::{GroupEvent, GroupEventType};

    let identity = Identity::generate();
    let now = time::now_ts().seconds.max(0) as u64;
    let event = GroupEvent::signed(
        &identity,
        42,
        GroupEventType::GroupMemberLeft,
        None,
        now,
        None,
    );

    assert_eq!(
        event.verify(now),
        Some((42, identity.device_id().to_owned()))
    );
    let (_, envelope_size) = encoded_sizes(discovery_packet::Body::GroupEvent(event.clone()));
    assert!(
        envelope_size <= 180,
        "group event was {envelope_size} bytes"
    );

    let mut tampered = event;
    tampered.event_type = GroupEventType::GroupDeleted.into();
    assert!(tampered.verify(now).is_none());
}
