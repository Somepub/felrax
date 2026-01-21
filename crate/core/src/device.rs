use rand::Rng;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub uid: String,
    pub callsign: String,
}

impl Device {
    pub fn new() -> Self {
        let uid = generate_device_uid();
        let callsign = generate_callsign_from_uid(&uid);

        Self { uid, callsign }
    }

    pub fn set_callsign(&mut self, callsign: String) {
        self.callsign = callsign;
    }
}

fn generate_callsign_from_uid(uid: &str) -> String {
    const PREFIXES: &[&str] = &[
        "Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot", "Golf", "Hotel", "Galileo",
    ];

    let prefix = PREFIXES[(uid.as_bytes()[0] as usize) % PREFIXES.len()];
    let suffix = &uid[..2].to_uppercase();

    format!("{prefix}{suffix}")
}

fn generate_device_uid() -> String {
    let mut rng = rand::rng();
    let bytes: [u8; 8] = rng.random();

    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}
