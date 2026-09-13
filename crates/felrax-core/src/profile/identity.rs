use crate::group::mls::MlsStorageData;
use ed25519_dalek::{Signer as _, SigningKey};
use rand::RngCore as _;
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
    #[serde(default)]
    #[zeroize(skip)]
    pub(crate) mls_storage: MlsStorageData,
}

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
            mls_storage: Default::default(),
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

    #[cfg(feature = "mls")]
    pub(crate) fn owns_public_key(&self, public_key: &[u8; 32]) -> bool {
        self.signing_key().verifying_key().to_bytes() == *public_key
    }

    pub fn device_id(&self) -> &str {
        &self.uid
    }

    pub fn mls_storage_group_count(&self) -> usize {
        self.mls_storage.group_state_count()
    }

    pub fn mls_storage_epoch_count(&self) -> usize {
        self.mls_storage.epoch_blob_count()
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
}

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

    let suffix = &uid[..2].to_uppercase();

    format!("{prefix}{suffix}")
}

fn generate_signing_secret() -> [u8; 32] {
    let mut secret = [0u8; 32];
    rand::rng().fill_bytes(&mut secret);
    secret
}

fn generate_encryption_secret() -> [u8; 32] {
    let mut secret = [0u8; 32];
    rand::rng().fill_bytes(&mut secret);
    secret
}

pub(crate) fn uid_for_public_key(public_key: &[u8; 32]) -> String {
    public_key
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
