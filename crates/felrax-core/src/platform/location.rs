//! Shared location models, provider policy, and platform-specific adapters.

mod cache;
mod coordinator;
pub mod model;
mod provider;
mod providers;
mod service;
mod settings;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(target_arch = "wasm32"))]
mod nmea;
#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_os = "windows")]
mod windows;

use crate::profile::{LocationMode, NativeLocationPlatform, Settings};
pub use cache::LastKnownLocationStore;
pub use coordinator::{LocationCoordinator, ProviderAction, ProviderChannel, ProviderPreference};
pub use model::{
    GpsLocation, GpsOrigin, GpsStateHandle, LocationFixState, LocationProviderKind,
    LocationReportState, LocationReportStateHandle, LocationStatus, LocationStatusHandle,
    MAX_ACCURACY_METERS, MAX_ALTITUDE_METERS, MAX_LATITUDE_DEGREES, MAX_LONGITUDE_DEGREES,
    MAX_SPEED_METERS_PER_SECOND, MIN_ALTITUDE_METERS, MIN_LATITUDE_DEGREES, MIN_LONGITUDE_DEGREES,
    MIN_SPEED_METERS_PER_SECOND, within,
};
pub use provider::{LocationEndpoints, LocationProvider};
pub use service::LocationService;
pub use settings::LocationSettings;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use provider::LocationProviderWorker;

#[cfg(target_os = "android")]
pub use android::AndroidLocationManager;

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub use providers::available_serial_ports;

pub struct PlatformLocationServices {
    pub location: std::sync::Arc<LocationService>,
    #[cfg(target_os = "android")]
    pub android_provider: std::sync::Arc<AndroidLocationManager>,
}

pub fn create_platform_location_services(
    dispatcher: crate::dispatcher::DispatcherHandle,
) -> PlatformLocationServices {
    #[cfg(target_os = "android")]
    {
        let provider = std::sync::Arc::new(AndroidLocationManager::new(dispatcher));
        PlatformLocationServices {
            location: std::sync::Arc::new(LocationService::new(provider.clone())),
            android_provider: provider,
        }
    }
    #[cfg(target_os = "linux")]
    {
        PlatformLocationServices {
            location: std::sync::Arc::new(LocationService::new(std::sync::Arc::new(
                linux::LinuxLocationManager::new(dispatcher),
            ))),
        }
    }
    #[cfg(target_os = "windows")]
    {
        PlatformLocationServices {
            location: std::sync::Arc::new(LocationService::new(windows::create_provider(
                dispatcher,
            ))),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        PlatformLocationServices {
            location: std::sync::Arc::new(LocationService::new(wasm::create_provider(dispatcher))),
        }
    }
    #[cfg(not(any(
        target_os = "android",
        target_os = "linux",
        target_os = "windows",
        target_arch = "wasm32"
    )))]
    PlatformLocationServices {
        location: std::sync::Arc::new(LocationService::new(std::sync::Arc::new(
            UnavailableLocationProvider,
        ))),
    }
}

#[cfg(not(any(
    target_os = "android",
    target_os = "linux",
    target_os = "windows",
    target_arch = "wasm32"
)))]
struct UnavailableLocationProvider;

#[cfg(not(any(
    target_os = "android",
    target_os = "linux",
    target_os = "windows",
    target_arch = "wasm32"
)))]
impl LocationProvider for UnavailableLocationProvider {
    fn configure_endpoints(&self, _: &LocationEndpoints) {}
    fn apply_settings(&self, _: LocationSettings) {}
    fn start_updates(&self) -> Result<(), String> {
        Err("Location is unavailable on this platform".to_owned())
    }
    fn stop_updates(&self) -> Result<(), String> {
        Ok(())
    }
}

pub fn searching_status(mode: LocationMode) -> LocationStatus {
    searching_status_for(mode, NativeLocationPlatform::default())
}

pub fn searching_status_for(
    mode: LocationMode,
    native_platform: NativeLocationPlatform,
) -> LocationStatus {
    #[cfg(not(target_arch = "wasm32"))]
    let _ = native_platform;
    let provider = match mode {
        LocationMode::WebNetwork => LocationProviderKind::Browser,
        LocationMode::Manual => LocationProviderKind::Unknown,
        #[cfg(target_arch = "wasm32")]
        LocationMode::Auto
        | LocationMode::Native
        | LocationMode::Gnss
        | LocationMode::Serial
        | LocationMode::Radio
            if native_platform == NativeLocationPlatform::Android =>
        {
            LocationProviderKind::AndroidGps
        }
        #[cfg(target_arch = "wasm32")]
        LocationMode::Network if native_platform == NativeLocationPlatform::Android => {
            LocationProviderKind::AndroidNetwork
        }
        #[cfg(target_arch = "wasm32")]
        LocationMode::Auto
        | LocationMode::Native
        | LocationMode::Gnss
        | LocationMode::Serial
        | LocationMode::Radio
            if native_platform == NativeLocationPlatform::Windows =>
        {
            LocationProviderKind::WindowsLocation
        }
        #[cfg(target_arch = "wasm32")]
        LocationMode::Auto
        | LocationMode::Native
        | LocationMode::Gnss
        | LocationMode::Serial
        | LocationMode::Radio
        | LocationMode::Network
            if native_platform == NativeLocationPlatform::Linux =>
        {
            LocationProviderKind::LinuxGpsd
        }
        #[cfg(target_os = "android")]
        LocationMode::Auto
        | LocationMode::Native
        | LocationMode::Gnss
        | LocationMode::Serial
        | LocationMode::Radio => LocationProviderKind::AndroidGps,
        #[cfg(target_os = "android")]
        LocationMode::Network => LocationProviderKind::AndroidNetwork,
        #[cfg(target_os = "windows")]
        LocationMode::Auto | LocationMode::Native | LocationMode::Gnss => {
            LocationProviderKind::WindowsLocation
        }
        #[cfg(target_os = "windows")]
        LocationMode::Network => LocationProviderKind::NetworkLocation,
        #[cfg(target_os = "windows")]
        LocationMode::Serial => LocationProviderKind::SerialGps,
        #[cfg(target_os = "windows")]
        LocationMode::Radio => LocationProviderKind::Nmea,
        #[cfg(target_os = "linux")]
        LocationMode::Auto | LocationMode::Native | LocationMode::Gnss => {
            LocationProviderKind::LinuxGpsd
        }
        #[cfg(target_os = "linux")]
        LocationMode::Network => LocationProviderKind::NetworkLocation,
        #[cfg(target_os = "linux")]
        LocationMode::Serial => LocationProviderKind::SerialGps,
        #[cfg(target_os = "linux")]
        LocationMode::Radio => LocationProviderKind::Nmea,
        #[cfg(not(any(target_os = "android", target_os = "windows", target_os = "linux")))]
        LocationMode::Auto
        | LocationMode::Native
        | LocationMode::Gnss
        | LocationMode::Serial
        | LocationMode::Radio
        | LocationMode::Network => LocationProviderKind::Unknown,
    };
    LocationStatus::now(
        provider,
        if mode == LocationMode::Manual {
            LocationFixState::Disabled
        } else {
            LocationFixState::Searching
        },
        mode != LocationMode::Manual,
    )
}

pub fn apply_profile_settings(
    manager: &LocationService,
    settings: &Settings,
) -> Result<(), String> {
    manager.configure_endpoints(LocationEndpoints {
        gpsd_address: settings.linux_gpsd_address.clone(),
        serial_port: settings.serial_gps_port.clone(),
        serial_baud_rate: settings.serial_gps_baud_rate,
        radio_port: settings.radio_gnss_port,
        location_api_url: settings.linux_location_api_url.clone(),
    });
    let interval_ms = settings.location_interval_seconds() as i64 * 1000;
    let preference = ProviderPreference::from_location_mode(settings.location_mode);
    log::info!(
        "Applying location provider mode={} enabled={} interval={}ms power_mode={} native_available={}",
        settings.location_mode.label(),
        settings.location_enabled,
        interval_ms,
        settings.location_power_mode.label(),
        settings.native_location_available,
    );
    if !settings.location_enabled {
        manager.apply_settings(LocationSettings::new(
            false,
            interval_ms,
            preference,
            settings.location_power_mode,
        ));
        return manager.stop_location_updates();
    }
    if settings.location_mode == LocationMode::WebNetwork {
        #[cfg(not(target_arch = "wasm32"))]
        manager.stop_location_updates()?;
        #[cfg(target_arch = "wasm32")]
        {
            manager.apply_settings(LocationSettings::new(
                true,
                interval_ms,
                preference,
                settings.location_power_mode,
            ));
            manager.start_location_updates()?;
        }
    } else if settings.location_mode == LocationMode::Manual {
        manager.stop_location_updates()?;
    } else {
        #[cfg(target_arch = "wasm32")]
        manager.stop_location_updates()?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            manager.apply_settings(LocationSettings::new(
                true,
                interval_ms,
                preference,
                settings.location_power_mode,
            ));
            manager.start_location_updates()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        GpsLocation, GpsOrigin, LocationProviderKind, MAX_ACCURACY_METERS, MAX_ALTITUDE_METERS,
    };
    fn fix() -> GpsLocation {
        GpsLocation {
            latitude: 59.437,
            longitude: 24.7536,
            accuracy: 5.0,
            altitude: Some(41.6),
            speed: Some(3.25),
            heading_deg: Some(90.0),
            timestamp: 1,
            origin: GpsOrigin::Device,
            provider: LocationProviderKind::AndroidGps,
            elapsed_realtime_ns: None,
        }
    }

    #[test]
    fn discards_sentinel_altitude_and_speed() {
        let sanitized = GpsLocation {
            altitude: Some(f64::MAX),
            speed: Some(f64::MAX),
            heading_deg: Some(f64::NAN),
            ..fix()
        }
        .sanitized()
        .expect("position is valid");

        assert_eq!(sanitized.altitude, None);
        assert_eq!(sanitized.speed, None);
        assert_eq!(sanitized.heading_deg, None);
    }

    #[test]
    fn discards_out_of_range_altitude_and_negative_speed() {
        let sanitized = GpsLocation {
            altitude: Some(MAX_ALTITUDE_METERS + 1.0),
            speed: Some(-1.0),
            ..fix()
        }
        .sanitized()
        .expect("position is valid");

        assert_eq!(sanitized.altitude, None);
        assert_eq!(sanitized.speed, None);
    }

    #[test]
    fn keeps_plausible_values() {
        let sanitized = fix().sanitized().expect("position is valid");

        assert_eq!(sanitized.altitude, Some(41.6));
        assert_eq!(sanitized.speed, Some(3.25));
        assert_eq!(sanitized.heading_deg, Some(90.0));
        assert_eq!(sanitized.accuracy, 5.0);
    }

    #[test]
    fn normalizes_heading_and_clamps_accuracy() {
        let sanitized = GpsLocation {
            heading_deg: Some(-90.0),
            accuracy: MAX_ACCURACY_METERS * 2.0,
            ..fix()
        }
        .sanitized()
        .expect("position is valid");

        assert_eq!(sanitized.heading_deg, Some(270.0));
        assert_eq!(sanitized.accuracy, MAX_ACCURACY_METERS);
        assert_eq!(
            GpsLocation {
                accuracy: f64::INFINITY,
                ..fix()
            }
            .sanitized()
            .expect("position is valid")
            .accuracy,
            0.0
        );
    }

    #[test]
    fn rejects_unusable_positions() {
        for (latitude, longitude) in [
            (f64::MAX, 24.7536),
            (f64::NAN, 24.7536),
            (59.437, f64::INFINITY),
            (91.0, 24.7536),
            (59.437, -181.0),
        ] {
            assert!(
                GpsLocation {
                    latitude,
                    longitude,
                    ..fix()
                }
                .sanitized()
                .is_none()
            );
        }
    }
}
