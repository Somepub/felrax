use rand::Rng;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub uid: String,
    pub callsign: String,
}

impl Device {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref();
        // add settings.json later or smth
        let path = dir.join("device.json");

        if let Ok(data) = fs::read_to_string(&path) {
            if let Ok(device) = serde_json::from_str::<Device>(&data) {
                return device;
            }
        }

        let device = Self::generate();
        let _ = fs::create_dir_all(dir);
        let _ = fs::write(&path, serde_json::to_string_pretty(&device).unwrap());
        device
    }

    pub fn set_callsign(&mut self, callsign: String, dir: impl AsRef<Path>) {
        self.callsign = callsign;
        let _ = fs::write(
            dir.as_ref().join("device.json"),
            serde_json::to_string_pretty(self).unwrap(),
        );
    }

    fn generate() -> Self {
        let uid = generate_device_uid();
        let callsign = generate_callsign_from_uid(&uid);
        Self { uid, callsign }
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
