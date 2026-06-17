use rand::Rng;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::group::{Group, GroupId, PUBLIC_NAME};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum ScreenOrientation {
    #[default]
    Auto,
    Landscape,
    Portrait,
}

impl ScreenOrientation {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Landscape => "Landscape",
            Self::Portrait => "Portrait",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum LocationSource {
    #[default]
    Auto,
    GpsOnly,
    NetworkOnly,
}

// TODOO:: Seperate file?
impl LocationSource {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::GpsOnly => "GPS",
            Self::NetworkOnly => "Network",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum ReportingRate {
    #[default]
    Default,
    Fast,
    BatterySaver,
    Manual,
}

impl ReportingRate {
    pub const ALL: &'static [ReportingRate] = &[
        ReportingRate::Default,
        ReportingRate::Fast,
        ReportingRate::BatterySaver,
        ReportingRate::Manual,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::Default => "Default (1 min)",
            Self::Fast => "Fast (30 s)",
            Self::BatterySaver => "Battery Saver (2 min)",
            Self::Manual => "Manual",
        }
    }

    pub fn interval_seconds(&self, manual: u32) -> u32 {
        match self {
            Self::Default => 60,
            Self::Fast => 30,
            Self::BatterySaver => 120,
            Self::Manual => manual,
        }
    }
}

fn default_manual_interval() -> u32 {
    30
}

fn default_location_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub uid: String,
    pub callsign: String,
    pub device_path: PathBuf,

    #[serde(default = "default_location_enabled")]
    pub location_enabled: bool,
    #[serde(default)]
    pub location_source: LocationSource,
    #[serde(default)]
    pub reporting_rate: ReportingRate,
    #[serde(default = "default_manual_interval")]
    pub manual_interval_seconds: u32,
    #[serde(default = "default_groups")]
    pub groups: HashMap<String, Group>,
    #[cfg(any(target_os = "android", feature = "wasm"))]
    #[serde(default)]
    pub screen_orientation: ScreenOrientation,
}

fn default_groups() -> HashMap<String, Group> {
    let mut map = HashMap::new();
    map.insert(PUBLIC_NAME.to_string(), Group::public());
    map
}

impl Device {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref();
        let path = dir.join("device.json");

        if let Ok(data) = fs::read_to_string(&path) {
            if let Ok(device) = serde_json::from_str::<Device>(&data) {
                return device;
            }
        }

        let device = Self::generate(path.clone());
        let _ = fs::create_dir_all(dir);
        let _ = fs::write(&path, serde_json::to_string_pretty(&device).unwrap());

        device
    }

    pub fn save(&self) {
        let _ = fs::write(
            &self.device_path,
            serde_json::to_string_pretty(self).unwrap(),
        );
    }

    pub fn set_callsign(&mut self, callsign: String) {
        self.callsign = callsign;
        self.save();
    }

    fn generate(device_path: PathBuf) -> Self {
        let mut device = Self::generate_default();
        device.device_path = device_path;
        device
    }

    pub fn generate_default() -> Self {
        let uid = generate_device_uid();
        let callsign = generate_callsign_from_uid(&uid);
        Self {
            uid,
            callsign,
            device_path: PathBuf::new(),
            location_enabled: true,
            location_source: LocationSource::Auto,
            reporting_rate: ReportingRate::Default,
            manual_interval_seconds: 30,
            groups: Default::default(),
            #[cfg(any(target_os = "android", feature = "wasm"))]
            screen_orientation: ScreenOrientation::default(),
        }
    }

    pub fn is_in_group(&self, group_id: GroupId) -> bool {
        self.groups.values().any(|group| group.id == group_id)
    }

    pub fn add_group(&mut self, name: impl Into<String>) {
        let name = name.into();
        let group = Group::new(&name);
        self.groups.entry(name).or_insert(group);
        self.save();
    }

    pub fn remove_group(&mut self, name: &str) {
        if name.eq_ignore_ascii_case(PUBLIC_NAME) {
            return;
        }
        self.groups.remove(name);
        self.save();
    }

    pub fn active_send_groups(&self) -> Vec<u32> {
        self.groups
            .values()
            .filter(|g| g.enabled && g.send)
            .map(|g| g.id)
            .collect()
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
