use super::{LocationEndpoints, LocationProvider, LocationSettings};
use std::sync::Arc;

pub struct LocationService {
    provider: Arc<dyn LocationProvider>,
}

impl LocationService {
    pub fn new(provider: Arc<dyn LocationProvider>) -> Self {
        Self { provider }
    }

    pub fn configure_endpoints(&self, endpoints: LocationEndpoints) {
        self.provider.configure_endpoints(&endpoints);
    }

    pub fn apply_settings(&self, settings: LocationSettings) {
        self.provider.apply_settings(settings);
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        self.provider.start_updates()
    }

    pub fn stop_location_updates(&self) -> Result<(), String> {
        self.provider.stop_updates()
    }
}
