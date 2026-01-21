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
    pub fn load_or_create_device(&mut self) -> Device {
        if let Some(device) = &self.device {
            return device.clone();
        }

        let device = Device::new();
        self.device = Some(device.clone());
        device
    }

    pub fn save_device(&mut self, device: Device) {
        self.device = Some(device);
    }
}
