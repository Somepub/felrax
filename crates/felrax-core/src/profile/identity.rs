use ed25519_dalek::SigningKey;
use rand::RngCore as _;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

#[derive(Debug, Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Identity {
    pub uid: String,
    pub callsign: String,
    pub(crate) signing_secret: [u8; 32],
    pub(crate) sequence_reservation: u64,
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
            sequence_reservation: 1,
        }
    }

    pub(crate) fn signing_key(&self) -> SigningKey {
        SigningKey::from_bytes(&self.signing_secret)
    }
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

pub(crate) fn uid_for_public_key(public_key: &[u8; 32]) -> String {
    public_key
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
