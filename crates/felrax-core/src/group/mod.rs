use std::num::NonZeroU128;

use rand::Rng as _;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

pub mod invite;

pub type GroupId = u128;

pub const UNSET: GroupId = 0;
pub const GROUP_ID_LEN: usize = 16;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    #[serde(default)]
    pub passphrase: String,
    #[serde(default)]
    pub traffic_key: String,
    #[serde(default)]
    pub key_epoch: u64,
    #[serde(default)]
    pub pin: String,
    pub receive: bool,
    pub send: bool,
    pub enabled: bool,
    #[serde(default)]
    pub auto_send: bool,
    #[serde(default)]
    pub location_send: bool,
}

impl Group {
    pub fn new(name: &str, passphrase: &str) -> Self {
        Self::new_with_id(random_group_id(), name, passphrase)
    }

    pub fn new_with_id(id: GroupId, name: &str, passphrase: &str) -> Self {
        Self {
            id: if id == UNSET { random_group_id() } else { id },
            name: name.to_string(),
            passphrase: passphrase.to_string(),
            traffic_key: Group::generate_passphrase(43),
            key_epoch: 1,
            pin: Group::generate_pin(),
            receive: true,
            send: true,
            enabled: true,
            auto_send: false,
            location_send: false,
        }
    }

    pub fn generate_passphrase(length: usize) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut rng = rand::rng();
        (0..length)
            .map(|_| ALPHABET[rng.random_range(0..ALPHABET.len())] as char)
            .collect()
    }

    pub fn generate_pin() -> String {
        format!("{:08}", rand::rng().random_range(10_000_000..100_000_000))
    }

    pub fn verification_pin(&self) -> String {
        if self.pin.len() == 8 && self.pin.chars().all(|ch| ch.is_ascii_digit()) {
            self.pin.clone()
        } else {
            format!("{:08}", 10_000_000 + self.id % 90_000_000)
        }
    }

    pub fn encryption_secret(&self) -> &str {
        if self.traffic_key.is_empty() {
            &self.passphrase
        } else {
            &self.traffic_key
        }
    }
}

pub fn random_group_id() -> GroupId {
    rand::random::<NonZeroU128>().get()
}

pub fn encode_group_id(id: GroupId) -> Vec<u8> {
    id.to_be_bytes().to_vec()
}

pub fn decode_group_id(bytes: &[u8]) -> Option<GroupId> {
    let bytes: [u8; GROUP_ID_LEN] = bytes.try_into().ok()?;
    Some(GroupId::from_be_bytes(bytes))
}

pub fn display_group_id(id: GroupId) -> String {
    format!("{id:032x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_ids_are_random_and_nonzero() {
        let first = Group::new("Alpha", "correct horse battery staple");
        let second = Group::new("Alpha", "correct horse battery staple");
        assert_ne!(first.id, UNSET);
        assert_ne!(second.id, UNSET);
        assert_ne!(first.id, second.id);
        assert_ne!(first.traffic_key, first.passphrase);
        assert_ne!(first.traffic_key, second.traffic_key);
        assert_eq!(first.traffic_key.len(), 43);
    }

    #[test]
    fn imported_group_preserves_authenticated_id() {
        assert_eq!(
            Group::new_with_id(42, "Alpha", "correct horse battery staple").id,
            42
        );
    }
}
