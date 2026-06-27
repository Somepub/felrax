use rand::Rng;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Identity {
    pub uid: String,
    pub callsign: String,
}

impl Identity {
    pub fn generate() -> Self {
        let uid = generate_uid();

        Self {
            callsign: generate_callsign(&uid),
            uid,
        }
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

fn generate_uid() -> String {
    let mut rng = rand::rng();

    let bytes: [u8; 8] = rng.random();

    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}
