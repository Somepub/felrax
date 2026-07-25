use blake2::{Blake2s256, Digest as _};
use rand::Rng as _;
use serde::{Deserialize, Serialize};

pub mod invite;

pub type GroupId = u32;

pub const UNSET: GroupId = 0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    #[serde(default)]
    pub passphrase: String,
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
        Self {
            id: Group::group_id(name, passphrase),
            name: name.to_string(),
            passphrase: passphrase.to_string(),
            pin: Group::generate_pin(),
            receive: true,
            send: true,
            enabled: true,
            auto_send: false,
            location_send: false,
        }
    }

    pub fn group_id(name: &str, passphrase: &str) -> GroupId {
        let mut material = Vec::with_capacity(name.len() + passphrase.len() + 1);
        material.extend_from_slice(name.trim().as_bytes());
        material.push(0);
        material.extend_from_slice(passphrase.as_bytes());
        let digest = Blake2s256::digest(&material);
        let id = u32::from_le_bytes(digest[..4].try_into().expect("digest prefix length"));
        if id == UNSET { 1 } else { id }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_credentials_have_same_id() {
        assert_eq!(
            Group::group_id("Alpha", "correct horse battery staple"),
            Group::group_id("Alpha", "correct horse battery staple")
        );
    }

    #[test]
    fn passphrase_changes_id() {
        assert_ne!(
            Group::group_id("Alpha", "correct horse battery staple"),
            Group::group_id("Alpha", "another sufficiently long passphrase")
        );
    }
}
