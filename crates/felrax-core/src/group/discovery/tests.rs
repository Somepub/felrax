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
fn invalid_key_package_response_does_not_consume_pending_request() {
    let discovery = DiscoveryService::new(Arc::new(NetworkBus::new()));
    let requester = Identity::generate();
    let responder = Identity::generate();
    let device = nearby(&responder, DISCOVERY_A, 200);
    let request = discovery.request_key_package(&requester, device, 42, 100);
    let mut response = KeyPackageResponse {
        request_id: request.request_id.clone(),
        key_package: vec![1, 2, 3],
        expires_at: request.expires_at,
        responder_signing_public_key: Vec::new(),
        signature: Vec::new(),
    };
    sign_key_package_response(&responder, &mut response);

    let mut tampered = response.clone();
    tampered.key_package.push(4);
    assert!(
        discovery
            .take_key_package_response(&tampered, 101)
            .is_none()
    );
    assert!(
        discovery
            .take_key_package_response(&response, 101)
            .is_some()
    );
}

#[test]
fn key_package_request_is_not_recreated_while_pending() {
    let discovery = DiscoveryService::new(Arc::new(NetworkBus::new()));
    let requester = Identity::generate();
    let responder = Identity::generate();
    let device = nearby(&responder, "00000000-0000-0000-0000-000000000000", 700);
    let first = discovery.request_key_package(&requester, device.clone(), 77, 100);
    let second = discovery.request_key_package(&requester, device, 77, 101);
    assert_eq!(first.request_id, second.request_id);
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
#[cfg(feature = "mls")]
fn targeted_key_package_exchange_has_bounded_packets() {
    let discovery = DiscoveryService::new(Arc::new(NetworkBus::new()));
    let requester = Identity::generate();
    let mut responder = Identity::generate();
    let device = nearby(&responder, "00000000-0000-0000-0000-000000000000", 700);
    let request = discovery.request_key_package(&requester, device, 42, 100);
    let key_package = group::mls::generate_key_package(&mut responder).unwrap();
    let mut response = KeyPackageResponse {
        request_id: request.request_id.clone(),
        key_package,
        expires_at: request.expires_at,
        responder_signing_public_key: Vec::new(),
        signature: Vec::new(),
    };
    sign_key_package_response(&responder, &mut response);

    let request_sizes = encoded_sizes(discovery_packet::Body::KeyPackageRequest(request));
    let response_sizes =
        encoded_sizes(discovery_packet::Body::KeyPackageResponse(response.clone()));
    println!(
        "key request packet={} envelope={}; response packet={} envelope={}",
        request_sizes.0, request_sizes.1, response_sizes.0, response_sizes.1
    );
    assert!(request_sizes.1 <= 200);
    assert!(response_sizes.1 <= 480);
    assert!(
        discovery
            .take_key_package_response(&response, 101)
            .is_some()
    );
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
        protocol: group::GroupProtocol::Mls,
        static_key_packages: Vec::new(),
        signature: Vec::new(),
    };

    invite.sign(&identity);

    assert!(invite.verify());
    let proto = invite.to_proto().unwrap();
    assert_eq!(proto.group_id, 42_u128.to_be_bytes());
    assert_eq!(proto.members.len(), 2);
    assert!(proto.members.iter().any(|member| member.role == 1));

    invite.request_id = "transport-generated-request".to_owned();

    assert!(invite.verify());

    let mut tampered = invite.clone();
    tampered.group_name = "Tampered".to_owned();
    assert!(!tampered.verify());

    let mut tampered = invite.clone();
    tampered
        .members
        .get_mut(identity.device_id())
        .unwrap()
        .display_name = "Forged callsign".to_owned();
    assert!(!tampered.verify());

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
    sign_invite_decision(&identity, &mut decision);

    assert!(verify_invite_decision(&decision, 101));
    let (_, envelope_size) =
        encoded_sizes(discovery_packet::Body::InviteDecision(decision.clone()));
    assert!(envelope_size <= 320);

    decision.accepted = false;
    assert!(!verify_invite_decision(&decision, 101));
}
