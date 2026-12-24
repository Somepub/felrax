//! Windows-specific location service composition.

use super::{
    LocationEndpoints, LocationProvider, LocationSettings, ProviderPreference,
    providers::{
        NetworkLocationProvider, NmeaUdpLocationProvider, SerialLocationProvider,
        WindowsLocationProvider,
    },
};
use crate::dispatcher::DispatcherHandle;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowsProvider {
    Native,
    Network,
    Serial,
    Radio,
}

struct WindowsLocationService {
    native: WindowsLocationProvider,
    network: NetworkLocationProvider,
    serial: SerialLocationProvider,
    radio: NmeaUdpLocationProvider,
    settings: Mutex<LocationSettings>,
    active: Mutex<Option<WindowsProvider>>,
}

impl WindowsLocationService {
    fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            native: WindowsLocationProvider::new(dispatcher.clone()),
            network: NetworkLocationProvider::new(dispatcher.clone()),
            serial: SerialLocationProvider::new(dispatcher.clone()),
            radio: NmeaUdpLocationProvider::new(dispatcher),
            settings: Mutex::new(LocationSettings::default()),
            active: Mutex::new(None),
        }
    }

    fn provider_for(&self, provider: WindowsProvider) -> &dyn LocationProvider {
        match provider {
            WindowsProvider::Native => &self.native,
            WindowsProvider::Network => &self.network,
            WindowsProvider::Serial => &self.serial,
            WindowsProvider::Radio => &self.radio,
        }
    }

    fn selected_provider(settings: LocationSettings) -> WindowsProvider {
        match settings.preference {
            ProviderPreference::NetworkOnly => WindowsProvider::Network,
            ProviderPreference::Serial => WindowsProvider::Serial,
            ProviderPreference::Radio => WindowsProvider::Radio,
            ProviderPreference::Auto | ProviderPreference::SatelliteOnly => WindowsProvider::Native,
        }
    }
}

impl LocationProvider for WindowsLocationService {
    fn configure_endpoints(&self, endpoints: &LocationEndpoints) {
        self.native.configure_endpoints(endpoints);
        self.network.configure_endpoints(endpoints);
        self.serial.configure_endpoints(endpoints);
        self.radio.configure_endpoints(endpoints);
    }

    fn apply_settings(&self, settings: LocationSettings) {
        let selected = Self::selected_provider(settings);
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(previous) = *active
            && previous != selected
        {
            let _ = self.provider_for(previous).stop_updates();
            *active = None;
        }
        *self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
        self.provider_for(selected).apply_settings(settings);
    }

    fn start_updates(&self) -> Result<(), String> {
        let settings = *self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let selected = Self::selected_provider(settings);
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(previous) = *active
            && previous != selected
        {
            self.provider_for(previous).stop_updates()?;
            *active = None;
        }
        let provider = self.provider_for(selected);
        provider.apply_settings(settings);
        provider.start_updates()?;
        *active = Some(selected);
        Ok(())
    }

    fn stop_updates(&self) -> Result<(), String> {
        let active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(active) = active {
            self.provider_for(active).stop_updates()?;
        }
        Ok(())
    }
}

pub(super) fn create_provider(dispatcher: DispatcherHandle) -> Arc<dyn LocationProvider> {
    Arc::new(WindowsLocationService::new(dispatcher))
}
