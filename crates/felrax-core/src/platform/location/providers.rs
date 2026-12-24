//! Location sources shared by the operating-system adapters in `location/`.

#[cfg(target_os = "android")]
pub(crate) mod android_gnss;
#[cfg(target_os = "android")]
pub(crate) mod android_network;
#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) mod network;
#[cfg(not(target_arch = "wasm32"))]
mod nmea_udp;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod serial;
#[cfg(target_os = "windows")]
mod windows_location;

pub(super) use super::model::LocationProviderKind;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) use super::model::{GpsLocation, GpsOrigin};
#[cfg(not(target_arch = "wasm32"))]
pub(super) use super::model::{LocationFixState, LocationStatus};

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) use super::settings::LocationSettings;

#[cfg(target_arch = "wasm32")]
pub(super) use browser::BrowserLocationProvider;

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) use network::NetworkLocationProvider;

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub use serial::available_serial_ports;

#[cfg(target_os = "windows")]
pub(super) use windows_location::WindowsLocationProvider;

#[cfg(not(target_arch = "wasm32"))]
pub(super) use nmea_udp::NmeaUdpLocationProvider;

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) use serial::SerialLocationProvider;
