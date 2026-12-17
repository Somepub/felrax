//! Registry handling for group discovery.

use super::{
    BTreeMap, CAPABILITY_NETWORK, CAPABILITY_PRESENCE, DeviceAnnouncement, MAX_DISPLAY_NAME_BYTES,
    NearbyDevice, uid_for_public_key,
};
#[derive(Debug, Default)]
pub struct DiscoveryRegistry {
    devices: BTreeMap<String, NearbyDevice>,
}

impl DiscoveryRegistry {
    pub fn announce(&mut self, device: NearbyDevice) {
        if self.devices.values().any(|existing| {
            existing.device_id == device.device_id && existing.expires_at >= device.expires_at
        }) {
            return;
        }
        self.devices.retain(|discovery_id, existing| {
            discovery_id == &device.discovery_id || existing.device_id != device.device_id
        });
        self.devices.insert(device.discovery_id.clone(), device);
    }

    pub fn visible(&mut self, now: u64) -> Vec<NearbyDevice> {
        self.devices.retain(|_, device| now <= device.expires_at);
        self.devices.values().cloned().collect()
    }

    pub fn remove(&mut self, discovery_id: &str) -> Option<NearbyDevice> {
        self.devices.remove(discovery_id)
    }
}

pub(crate) fn uuid_bytes(value: &str) -> Option<Vec<u8>> {
    uuid::Uuid::parse_str(value)
        .ok()
        .map(|value| value.as_bytes().to_vec())
}

pub(crate) fn uuid_string(value: &[u8]) -> Option<String> {
    uuid::Uuid::from_slice(value)
        .ok()
        .map(|value| value.to_string())
}

pub(crate) fn capability_flags(capabilities: &[String]) -> u32 {
    capabilities.iter().fold(0, |flags, capability| {
        flags
            | match capability.as_str() {
                "network" => CAPABILITY_NETWORK,
                "presence" => CAPABILITY_PRESENCE,
                _ => 0,
            }
    })
}

pub(crate) fn capabilities_from_flags(flags: u32) -> Vec<String> {
    let mut capabilities = Vec::new();
    if flags & CAPABILITY_NETWORK != 0 {
        capabilities.push("network".to_owned());
    }
    if flags & CAPABILITY_PRESENCE != 0 {
        capabilities.push("presence".to_owned());
    }
    capabilities
}

pub(crate) fn device_from_announcement(value: DeviceAnnouncement) -> Option<NearbyDevice> {
    let signing_public_key: [u8; 32] = value.signing_public_key.try_into().ok()?;
    let device = NearbyDevice {
        discovery_id: uuid_string(&value.discovery_id)?,
        device_id: uid_for_public_key(&signing_public_key),
        display_name: value.display_name,
        signing_public_key,
        encryption_public_key: value.encryption_public_key.try_into().ok()?,
        capabilities: capabilities_from_flags(value.capability_flags),
        expires_at: value.expires_at,
        signature: value.signature,
    };
    device.verify().then_some(device)
}

pub(crate) fn valid_display_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_DISPLAY_NAME_BYTES
        && !value.chars().any(char::is_control)
}
