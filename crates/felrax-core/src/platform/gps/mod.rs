#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_arch = "wasm32")]
pub mod wasm;

use parking_lot::RwLock;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GpsOrigin {
    #[default]
    Device,
    Manual,
}

#[derive(Debug, Clone, Default)]
pub struct GpsLocation {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy: f64,
    pub altitude: Option<f64>,
    pub speed: Option<f64>,
    pub heading_deg: Option<f64>,
    pub timestamp: u64,
    pub origin: GpsOrigin,
}

pub type GpsStateHandle = Arc<RwLock<Option<GpsLocation>>>;

#[derive(Debug, Clone)]
pub struct GpsSettings {
    pub enabled: bool,
    pub interval_ms: u64,
}

impl Default for GpsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_ms: 1000,
        }
    }
}

#[cfg(target_os = "android")]
pub use android::AndroidGpsManager as GpsManager;

#[cfg(target_os = "linux")]
pub use linux::LinuxGpsManager as GpsManager;

#[cfg(target_os = "windows")]
pub use windows::WindowsGpsManager as GpsManager;

#[cfg(target_arch = "wasm32")]
pub use wasm::WasmGpsManager as GpsManager;
