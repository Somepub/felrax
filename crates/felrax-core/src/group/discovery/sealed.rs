use crate::{
    felrax_discovery::{DiscoveryPacket, SealedDiscovery, discovery_packet::Body},
    group::{Group, decode_group_id},
    profile::{Groups, Identity},
};
use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use ed25519_dalek::VerifyingKey;
use prost::Message;
use rand::RngExt;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

const NONCE_LEN: usize = 12;
const PACKET_ID_LEN: usize = 16;

struct Label {
    key: Vec<u8>,
    expires_at: u64,
}

impl Label {
    fn of(body: &Body) -> Option<Self> {
        let (key, expires_at) = match body {
            Body::Invite(invite) => (
                [b"invite".as_slice(), &invite.invite_id].concat(),
                invite.expires_at,
            ),
            Body::InviteDecision(decision) => (
                [
                    b"invite-decision".as_slice(),
                    &decision.invite_id,
                    &decision.signing_public_key,
                ]
                .concat(),
                decision.expires_at,
            ),
            Body::GroupEvent(event) => (
                [
                    b"group-event".as_slice(),
                    &event.group_id,
                    &event.event_type.to_be_bytes(),
                    &event.sender_signing_public_key,
                ]
                .concat(),
                event.expires_at,
            ),
            Body::Presence(presence) => (
                [b"presence".as_slice(), &presence.member_id].concat(),
                presence.expires_at,
            ),
            Body::Announcement(_) | Body::Sealed(_) => return None,
        };
        Some(Self { key, expires_at })
    }

    fn packet_id(&self, scope: &[u8]) -> Vec<u8> {
        let mut hasher = Sha256::new();
        hasher.update(b"felrax-sealed-discovery-id-v1");
        hasher.update(scope);
        hasher.update(&self.key);
        hasher.finalize()[..PACKET_ID_LEN].to_vec()
    }
}

impl SealedDiscovery {
    pub(crate) fn wrap(body: Body) -> Option<Body> {
        let target = match &body {
            Body::Invite(invite) => invite.target_signing_public_key.clone(),
            Body::GroupEvent(event) if !event.target_signing_public_key.is_empty() => {
                event.target_signing_public_key.clone()
            }
            _ => return Some(body),
        };
        Self::for_device(body, &target)
    }

    pub(crate) fn for_device(body: Body, target_signing_public_key: &[u8]) -> Option<Body> {
        let label = Label::of(&body)?;
        let recipient = VerifyingKey::from_bytes(target_signing_public_key.try_into().ok()?)
            .ok()?
            .to_montgomery()
            .to_bytes();
        let mut ephemeral = [0_u8; 32];
        rand::rng().fill(&mut ephemeral);
        let ephemeral = StaticSecret::from(ephemeral);
        let sealed = Self {
            target_signing_public_key: target_signing_public_key.to_vec(),
            ephemeral_public_key: PublicKey::from(&ephemeral).as_bytes().to_vec(),
            expires_at: label.expires_at,
            packet_id: label.packet_id(target_signing_public_key),
            ..Self::default()
        };
        let key = sealed.device_key(&ephemeral, &PublicKey::from(recipient))?;
        sealed.encrypt(&key, body).map(Body::Sealed)
    }

    pub(crate) fn for_group(body: Body, group: &Group) -> Option<Body> {
        let Some(key) = group.shared_key().map(|key| key.discovery_key(group.id)) else {
            return Some(body);
        };
        let label = Label::of(&body)?;
        let sealed = Self {
            group_id: group.id.to_be_bytes().to_vec(),
            expires_at: label.expires_at,
            packet_id: label.packet_id(&key),
            ..Self::default()
        };
        sealed.encrypt(&key, body).map(Body::Sealed)
    }

    pub(crate) fn open(&self, identity: &Identity, groups: &Groups) -> Option<Body> {
        let key = if self.group_id.is_empty() {
            if self.target_signing_public_key != identity.signing_public_key() {
                return None;
            }
            let ephemeral: [u8; 32] = self.ephemeral_public_key.as_slice().try_into().ok()?;
            let secret = StaticSecret::from(identity.signing_key().to_scalar_bytes());
            self.device_key(&secret, &PublicKey::from(ephemeral))?
        } else {
            let group_id = decode_group_id(&self.group_id)?;
            groups
                .entries
                .values()
                .find(|group| group.id == group_id)?
                .shared_key()?
                .discovery_key(group_id)
        };
        let nonce: [u8; NONCE_LEN] = self.nonce.as_slice().try_into().ok()?;
        let packet = Aes256Gcm::new_from_slice(&key)
            .ok()?
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &self.ciphertext,
                    aad: &self.associated_data(),
                },
            )
            .ok()?;
        let packet = DiscoveryPacket::decode(packet.as_slice()).ok()?;
        match packet.body? {
            _ if packet.version != 1 => None,
            Body::Sealed(_) => None,
            body => Some(body),
        }
    }

    fn encrypt(mut self, key: &[u8; 32], body: Body) -> Option<Self> {
        let mut nonce = [0_u8; NONCE_LEN];
        rand::rng().fill(&mut nonce);
        self.nonce = nonce.to_vec();
        let packet = DiscoveryPacket {
            version: 1,
            body: Some(body),
        }
        .encode_to_vec();
        self.ciphertext = Aes256Gcm::new_from_slice(key)
            .ok()?
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &packet,
                    aad: &self.associated_data(),
                },
            )
            .ok()?;
        Some(self)
    }

    fn device_key(&self, secret: &StaticSecret, public: &PublicKey) -> Option<[u8; 32]> {
        let shared = secret.diffie_hellman(public);
        if !shared.was_contributory() {
            return None;
        }
        let mut hasher = Sha256::new();
        hasher.update(b"felrax-sealed-discovery-v1");
        hasher.update(shared.as_bytes());
        hasher.update(&self.ephemeral_public_key);
        hasher.update(&self.target_signing_public_key);
        Some(hasher.finalize().into())
    }

    fn associated_data(&self) -> Vec<u8> {
        [
            self.target_signing_public_key.as_slice(),
            &self.group_id,
            &self.ephemeral_public_key,
            &self.expires_at.to_be_bytes(),
            &self.packet_id,
        ]
        .concat()
    }
}

#[cfg(test)]
mod tests {
    use super::{Body, Group, Groups, Identity, SealedDiscovery};
    use crate::{
        felrax_discovery::{GroupEvent, GroupEventType, GroupInvite, GroupPresence},
        group::{GroupProtocol, UNSET},
    };
    use prost::Message as _;

    fn invite_for(target: &Identity) -> Body {
        Body::Invite(GroupInvite {
            group_id: vec![7; 16],
            group_name: "Recon".to_owned(),
            invite_id: vec![9; 16],
            expires_at: 1_000,
            target_signing_public_key: target.signing_public_key().to_vec(),
            ..GroupInvite::default()
        })
    }

    #[test]
    fn only_the_target_device_can_open_a_sealed_invite() {
        let target = Identity::generate();
        let other = Identity::generate();
        let Body::Sealed(sealed) = SealedDiscovery::wrap(invite_for(&target)).unwrap() else {
            panic!("invite was not sealed");
        };

        assert!(sealed.open(&other, &Groups::default()).is_none());
        let Some(Body::Invite(invite)) = sealed.open(&target, &Groups::default()) else {
            panic!("target could not open the invite");
        };
        assert_eq!(invite.group_name, "Recon");
    }

    #[test]
    fn a_sealed_invite_does_not_show_the_group_or_its_name() {
        let target = Identity::generate();
        let Body::Sealed(sealed) = SealedDiscovery::wrap(invite_for(&target)).unwrap() else {
            panic!("invite was not sealed");
        };
        let wire = sealed.encode_to_vec();

        assert!(!wire.windows(5).any(|window| window == b"Recon"));
        assert!(!wire.windows(16).any(|window| window == [7; 16]));
    }

    #[test]
    fn tampering_with_the_visible_fields_is_rejected() {
        let target = Identity::generate();
        let Body::Sealed(mut sealed) = SealedDiscovery::wrap(invite_for(&target)).unwrap() else {
            panic!("invite was not sealed");
        };
        sealed.expires_at += 1;

        assert!(sealed.open(&target, &Groups::default()).is_none());
    }

    #[test]
    fn a_resent_invite_keeps_its_packet_id() {
        let target = Identity::generate();
        let ids = (0..2)
            .map(
                |_| match SealedDiscovery::wrap(invite_for(&target)).unwrap() {
                    Body::Sealed(sealed) => sealed.packet_id,
                    _ => panic!("invite was not sealed"),
                },
            )
            .collect::<Vec<_>>();

        assert_eq!(ids[0], ids[1]);
    }

    #[test]
    fn an_untargeted_group_event_stays_readable_by_the_group() {
        let body = Body::GroupEvent(GroupEvent {
            group_id: vec![7; 16],
            event_type: GroupEventType::GroupMemberLeft.into(),
            ..GroupEvent::default()
        });

        assert!(matches!(
            SealedDiscovery::wrap(body),
            Some(Body::GroupEvent(_))
        ));
    }

    fn presence() -> Body {
        Body::Presence(GroupPresence {
            group_ids: vec![vec![7; 16]],
            member_id: vec![3; 8],
            display_name: "Alpha".to_owned(),
            expires_at: 1_000,
            ..GroupPresence::default()
        })
    }

    #[test]
    fn group_presence_is_readable_only_with_the_group_key() {
        let owner = Identity::generate();
        let group = Group::new("Recon", &owner);
        let mut groups = Groups::default();
        let Body::Sealed(sealed) = SealedDiscovery::for_group(presence(), &group).unwrap() else {
            panic!("presence was not sealed");
        };
        let wire = sealed.encode_to_vec();
        assert!(!wire.windows(5).any(|window| window == b"Alpha"));

        assert!(sealed.open(&owner, &groups).is_none());
        groups.entries.insert(group.name.clone(), group);
        assert!(matches!(
            sealed.open(&owner, &groups),
            Some(Body::Presence(_))
        ));
    }

    #[test]
    fn a_group_without_a_shared_key_keeps_its_packets_readable() {
        let owner = Identity::generate();
        let group = Group::new_with_protocol(UNSET, "Relay", &owner, GroupProtocol::TransportOnly);

        assert!(matches!(
            SealedDiscovery::for_group(presence(), &group),
            Some(Body::Presence(_))
        ));
    }
}
