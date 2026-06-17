#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "windows")]
mod win;

use std::sync::{Arc, Mutex};

use log::debug;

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

#[cfg(all(not(target_os = "android"), feature = "native"))]
lazy_static::lazy_static! {
    static ref DESKTOP_GPS_SETTINGS: Arc<Mutex<GpsSettings>> =
        Arc::new(Mutex::new(GpsSettings::default()));
}

pub fn apply_settings(enabled: bool, interval_ms: i64, source: i32) {
    debug!(
        "apply_settings: enabled={} interval_ms={} source={}",
        enabled, interval_ms, source
    );
    #[cfg(target_os = "android")]
    {
        android::apply_settings(enabled, interval_ms, source);
    }
    #[cfg(all(not(target_os = "android"), feature = "native"))]
    {
        let mut s = DESKTOP_GPS_SETTINGS.lock().unwrap();
        s.enabled = enabled;
        s.interval_ms = interval_ms.max(100) as u64;
    }
}

#[cfg(all(not(target_os = "android"), feature = "native"))]
pub struct DesktopGpsManager {
    callback: GpsCallback,
}

#[cfg(all(not(target_os = "android"), feature = "native"))]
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

    pub fn apply_settings(&self, enabled: bool, interval_ms: i64, source: i32) {
        apply_settings(enabled, interval_ms, source);
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        return linux::start_gpsd(self.callback.clone(), DESKTOP_GPS_SETTINGS.clone());

        #[cfg(target_os = "windows")]
        return win::start_windows_location(self.callback.clone(), DESKTOP_GPS_SETTINGS.clone());

        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        Err("GPS not supported on this platform".to_string())
    }
}

#[cfg(target_os = "android")]
pub type GpsManager = android::AndroidGpsManager;

#[cfg(all(not(target_os = "android"), feature = "native"))]
pub type GpsManager = DesktopGpsManager;
