//! Ed25519 signing and X25519 encryption identity stored with the local profile.
//! The full signing public key determines the stable device UID. Callsigns are
//! mutable display names; the 16-byte wire ID is only a compact roster lookup key.

use ed25519_dalek::{Signer as _, SigningKey};
use rand::RngExt as _;
use serde::{Deserialize, Serialize};
use web_time::{SystemTime, UNIX_EPOCH};
use zeroize::{Zeroize, ZeroizeOnDrop};

#[derive(Debug, Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Identity {
    pub uid: String,
    pub callsign: String,
    pub(crate) signing_secret: [u8; 32],
    #[serde(default = "generate_encryption_secret")]
    pub(crate) encryption_secret: [u8; 32],
    #[serde(default = "initial_sequence_reservation")]
    pub(crate) sequence_reservation: u64,
}

pub(crate) const WIRE_DEVICE_ID_LEN: usize = 16;

impl Identity {
    pub fn generate() -> Self {
        let signing_secret = generate_signing_secret();
        let uid = uid_for_public_key(
            &SigningKey::from_bytes(&signing_secret)
                .verifying_key()
                .to_bytes(),
        );

        Self {
            callsign: generate_callsign(&uid),
            uid,
            signing_secret,
            encryption_secret: generate_encryption_secret(),
            sequence_reservation: initial_sequence_reservation(),
        }
    }

    pub(crate) fn signing_key(&self) -> SigningKey {
        SigningKey::from_bytes(&self.signing_secret)
    }

    pub(crate) fn canonical_uid(&self) -> String {
        uid_for_public_key(&self.signing_key().verifying_key().to_bytes())
    }

    pub(crate) fn normalize_uid(&mut self) -> bool {
        let canonical = self.canonical_uid();
        if self.uid == canonical {
            return false;
        }

        self.uid = canonical;
        true
    }

    pub fn device_id(&self) -> &str {
        &self.uid
    }

    pub fn signing_public_key(&self) -> [u8; 32] {
        self.signing_key().verifying_key().to_bytes()
    }

    pub fn encryption_public_key(&self) -> [u8; 32] {
        x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from(self.encryption_secret))
            .to_bytes()
    }

    pub(crate) fn sign_bytes(&self, bytes: &[u8]) -> [u8; 64] {
        self.signing_key().sign(bytes).to_bytes()
    }

    pub fn device_auth(&self, expires_at: u64) -> Vec<u8> {
        let expires_at = expires_at.to_be_bytes();
        let message = [
            DEVICE_AUTH_DOMAIN,
            self.signing_public_key().as_slice(),
            &expires_at,
        ]
        .concat();
        [expires_at.as_slice(), &self.sign_bytes(&message)].concat()
    }
}

pub const DEVICE_AUTH_SECONDS: u64 = 7 * 24 * 60 * 60;
const DEVICE_AUTH_DOMAIN: &[u8] = b"felrax-device-auth-v1";

fn initial_sequence_reservation() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .saturating_mul(1_000)
        .min(u64::MAX as u128) as u64
}

fn generate_callsign(uid: &str) -> String {
    const PREFIXES: &[&str] = &[
        "Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot", "Golf", "Hotel", "Galileo",
    ];

    let prefix = PREFIXES[(uid.as_bytes()[0] as usize) % PREFIXES.len()];

    let suffix = uid.get(2..6).unwrap_or("0000").to_uppercase();

    format!("{prefix}{suffix}")
}

fn generate_signing_secret() -> [u8; 32] {
    let mut secret = [0u8; 32];
    rand::rng().fill(&mut secret);
    secret
}

fn generate_encryption_secret() -> [u8; 32] {
    let mut secret = [0u8; 32];
    rand::rng().fill(&mut secret);
    secret
}

pub(crate) fn uid_for_public_key(public_key: &[u8; 32]) -> String {
    public_key
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn wire_device_id_from_public_key(public_key: &[u8; 32]) -> Vec<u8> {
    public_key[..WIRE_DEVICE_ID_LEN].to_vec()
}

#[cfg(test)]
mod tests {
    use super::Identity;
    #[test]
    fn missing_sequence_reservation_migrates_above_zero() {
        let identity = Identity::generate();
        let json = serde_json::json!({
            "uid": identity.uid,
            "callsign": identity.callsign,
            "signing_secret": identity.signing_secret,
        });

        let migrated: Identity = serde_json::from_value(json).unwrap();
        assert!(migrated.sequence_reservation > 0);
        assert_ne!(migrated.encryption_secret, [0; 32]);
    }

    #[test]
    fn normalize_uid_derives_it_from_the_signing_key() {
        let mut identity = Identity::generate();
        let expected = identity.canonical_uid();
        identity.uid = "incorrect-stored-uid".to_owned();

        assert!(identity.normalize_uid());
        assert_eq!(identity.uid, expected);
        assert!(!identity.normalize_uid());
    }
}
