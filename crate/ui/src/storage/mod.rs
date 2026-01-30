use felrax_core::device::Device;

#[derive(serde::Deserialize, serde::Serialize, Clone)]
pub struct AppStorage {
    device: Option<Device>,
}

impl Default for AppStorage {
    fn default() -> Self {
        Self { device: None }
    }
}

impl AppStorage {
    pub fn load_device(&mut self, device: Device) -> Device {
        self.device = Some(device.clone());
        device
    }

    pub fn save_device(&mut self, device: Device) {
        self.device = Some(device);
    }
}
