#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "windows")]
mod win;

#[cfg(target_os = "android")]
use android::AndroidGpsManager;

use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct GpsLocation {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy: f64,
    pub altitude: Option<f64>,
    pub speed: Option<f64>,
    pub heading_deg: Option<f64>,
    pub timestamp: u64,
}

pub type GpsCallback = Arc<Mutex<Option<Box<dyn Fn(GpsLocation) + Send + 'static>>>>;

#[cfg(not(target_os = "android"))]
pub struct DesktopGpsManager {
    callback: GpsCallback,
}

#[cfg(not(target_os = "android"))]
impl DesktopGpsManager {
    pub fn new() -> Self {
        Self {
            callback: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_location_callback<F>(&self, callback: F)
    where
        F: Fn(GpsLocation) + Send + 'static,
    {
        *self.callback.lock().unwrap() = Some(Box::new(callback));
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        return linux::start_gpsd(self.callback.clone());

        #[cfg(target_os = "windows")]
        return win::start_windows_location(self.callback.clone());

        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        Err("GPS not supported on this platform".to_string())
    }
}

#[cfg(target_os = "android")]
pub type GpsManager = AndroidGpsManager;

#[cfg(not(target_os = "android"))]
pub type GpsManager = DesktopGpsManager;
